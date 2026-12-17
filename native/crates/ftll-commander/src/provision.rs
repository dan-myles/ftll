//! Boat machines (V1, `docs/BOAT.md`): the commander rents Linux VMs from Boat and adds them to
//! the fleet as ordinary satellites. The work is `ftll-provision`'s; this module plugs the
//! commander in:
//!
//! - the ledger, in the commander's own database (subject `provision`);
//! - the key, in the commander's vault ([`Commander::secrets`]), resolved per call;
//! - [`Fleet`]: a one-use satellite pairing, the satellite's health (registered over its link, its
//!   OpenCode answering, both versions the ones installed), its load, cordon and revoke;
//! - the release, pinned from this commander's own signed GitHub release;
//! - `provision.*` commands, run in the background where they wait on the provider;
//! - reconcile at start and every [`RECONCILE`], and a refresh of both states every [`REFRESH`].

use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use ftll_protocol::link::Role;
use ftll_protocol::provision::{self as wire, Command, Reply};
use ftll_protocol::{ErrorCode, MachineId, RpcError};
use ftll_provision::boat::{BoatProvider, KeySource};
use ftll_provision::bootstrap::{Layout, PairingLink};
use ftll_provision::connect::{Connector, LiveProvider, MakeProvider};
use ftll_provision::drive::{AfterDrain, Driver, Fleet, FleetView, Pinner};
use ftll_provision::guard::{self, Guard};
use ftll_provision::ledger::{Health, Intent, Ledger, Request};
use ftll_provision::provider::{BoxFuture, MachineProvider, Size};
use ftll_secrets::{SecretError, SecretStore};

use crate::Commander;
use crate::auth::Identity;

/// The ledger's tables, in the commander's database.
pub use ftll_provision::ledger::SUBJECT;

/// The one provider so far.
const BOAT: &str = "boat";
/// How often reconcile runs while a provider is connected.
pub const RECONCILE: Duration = Duration::from_secs(5 * 60);
/// How often both states of each settled machine are read again.
pub const REFRESH: Duration = Duration::from_secs(60);
/// How long a rented machine's pairing link lasts: the setup uses it within minutes.
const PAIRING_TTL_SECS: u32 = 1800;
/// `FTLL_BOAT_API` points the adapter at another Boat (a test's).
pub const API_ENV: &str = "FTLL_BOAT_API";

fn now() -> i64 {
    ftll_store::now()
}

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

fn refused(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::BadRequest, error.to_string())
}

/// The commander's rented machines.
pub struct Provision {
    ledger: Arc<Mutex<Ledger>>,
    parts: OnceLock<Parts>,
    /// Makes the provider for a key: Boat's API, or a test's stand-in.
    make: Arc<Mutex<MakeProvider>>,
    pinner: Arc<Mutex<Arc<dyn Pinner>>>,
    layout: Mutex<Layout>,
    /// This commander's VMs at Boat with no record, from the last reconcile.
    orphans: Mutex<Vec<String>>,
}

/// The commander's vault, looked up on every call, so `Commander::set_secrets` (an operator's
/// vault, or a test's) takes effect at once.
struct CommanderVault(Weak<Commander>);

impl CommanderVault {
    fn store(&self) -> Result<Arc<dyn SecretStore>, SecretError> {
        self.0
            .upgrade()
            .map(|c| c.secrets())
            .ok_or_else(|| SecretError::Unavailable {
                reason: "the construct is stopping".into(),
            })
    }
}

impl SecretStore for CommanderVault {
    fn scheme(&self) -> ftll_secrets::Scheme {
        self.store()
            .map_or(ftll_secrets::Scheme::Keychain, |s| s.scheme())
    }
    fn describe(&self) -> String {
        self.store().map_or_else(|e| e.to_string(), |s| s.describe())
    }
    fn status(&self) -> ftll_secrets::Status {
        match self.store() {
            Ok(store) => store.status(),
            Err(error) => ftll_secrets::Status::Unavailable {
                reason: error.to_string(),
            },
        }
    }
    fn resolve(&self, reference: &ftll_secrets::SecretRef) -> Result<ftll_secrets::SecretValue, SecretError> {
        self.store()?.resolve(reference)
    }
    fn put(
        &self,
        name: &ftll_secrets::SecretName,
        value: &ftll_secrets::SecretValue,
        metadata: ftll_secrets::Metadata,
    ) -> Result<ftll_secrets::SecretRef, SecretError> {
        self.store()?.put(name, value, metadata)
    }
    fn rotate(
        &self,
        reference: &ftll_secrets::SecretRef,
        value: &ftll_secrets::SecretValue,
    ) -> Result<ftll_secrets::SecretRef, SecretError> {
        self.store()?.rotate(reference, value)
    }
    fn delete(&self, reference: &ftll_secrets::SecretRef) -> Result<(), SecretError> {
        self.store()?.delete(reference)
    }
}

struct Parts {
    connector: Arc<Connector>,
    driver: Arc<Driver>,
}

/// The pinner a commander starts with: its own release on GitHub.
fn default_pinner() -> Arc<dyn Pinner> {
    Arc::new(ftll_provision::pin::ReleasePinner::github(env!(
        "CARGO_PKG_VERSION"
    )))
}

fn default_make() -> MakeProvider {
    let api = std::env::var(API_ENV).unwrap_or_else(|_| ftll_provision::boat::API.to_owned());
    Arc::new(move |key: KeySource| Arc::new(BoatProvider::with_api(&api, key)) as Arc<dyn MachineProvider>)
}

impl Provision {
    fn orphans(&self) -> Vec<String> {
        self.orphans.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Opens the ledger in the commander's database. Blocks: call from a blocking thread.
    pub fn open(dir: &Path) -> std::io::Result<Self> {
        let ledger = Ledger::open(&dir.join(crate::core::DATABASE)).map_err(std::io::Error::other)?;
        Ok(Self {
            ledger: Arc::new(Mutex::new(ledger)),
            parts: OnceLock::new(),
            make: Arc::new(Mutex::new(default_make())),
            pinner: Arc::new(Mutex::new(default_pinner())),
            layout: Mutex::new(Layout::boat()),
            orphans: Mutex::new(Vec::new()),
        })
    }

    /// Uses `make` for provider calls from now on (tests: a mock provider).
    pub fn set_provider(&self, make: MakeProvider) {
        *self.make.lock().unwrap_or_else(|e| e.into_inner()) = make;
    }

    /// Pins releases with `pinner` from now on (tests: a stand-in GitHub).
    pub fn set_pinner(&self, pinner: Arc<dyn Pinner>) {
        *self.pinner.lock().unwrap_or_else(|e| e.into_inner()) = pinner;
    }

    /// Where the setup puts things on a new machine (tests: a throwaway folder, no service).
    pub fn set_layout(&self, layout: Layout) {
        if let Some(driver) = self.driver() {
            *driver.layout.lock().unwrap_or_else(|e| e.into_inner()) = layout.clone();
        }
        *self.layout.lock().unwrap_or_else(|e| e.into_inner()) = layout;
    }

    pub fn ledger(&self) -> &Arc<Mutex<Ledger>> {
        &self.ledger
    }

    fn parts(&self) -> Result<&Parts, RpcError> {
        self.parts
            .get()
            .ok_or_else(|| RpcError::new(ErrorCode::Unreachable, "the construct is still starting"))
    }

    /// The driver, once started.
    pub fn driver(&self) -> Option<&Arc<Driver>> {
        self.parts.get().map(|parts| &parts.driver)
    }
}

/// Wires the driver to `commander` and starts reconcile and refresh.
pub fn start(commander: &Arc<Commander>) {
    let provision = commander.provision();
    let make = provision.make.clone();
    let clock: ftll_provision::drive::Clock = Arc::new(now);
    let connector = Arc::new(Connector {
        provider: BOAT,
        store: Arc::new(CommanderVault(Arc::downgrade(commander))),
        ledger: provision.ledger.clone(),
        make: Arc::new(move |key| (make.lock().unwrap_or_else(|e| e.into_inner()).clone())(key)),
        clock: clock.clone(),
    });
    let mut driver = Driver::new(
        Arc::new(LiveProvider {
            connector: connector.clone(),
        }),
        provision.ledger.clone(),
        Arc::new(CommanderFleet {
            commander: Arc::downgrade(commander),
        }),
        Arc::new(LivePinner(provision.pinner.clone())),
        commander.log().to_string(),
    );
    driver.clock = clock;
    driver.layout = Mutex::new(provision.layout.lock().unwrap_or_else(|e| e.into_inner()).clone());
    // Every write to the ledger (a flow's step, a refresh) wakes fleet subscribers.
    let weak = Arc::downgrade(commander);
    provision
        .ledger
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .on_change(move || {
            if let Some(commander) = weak.upgrade() {
                commander.fleet().touch();
            }
        });
    if provision
        .parts
        .set(Parts {
            connector,
            driver: Arc::new(driver),
        })
        .is_err()
    {
        return;
    }
    tokio::spawn(run(Arc::downgrade(commander)));
}

/// Reconcile at start and every [`RECONCILE`]; refresh every [`REFRESH`].
async fn run(commander: Weak<Commander>) {
    let mut since_reconcile = RECONCILE;
    loop {
        let Some(commander) = commander.upgrade() else {
            return;
        };
        let provision = commander.provision();
        let connected = provision
            .ledger
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .connected(BOAT)
            .ok()
            .flatten()
            .is_some();
        if connected && let Some(driver) = provision.driver().cloned() {
            if since_reconcile >= RECONCILE {
                since_reconcile = Duration::ZERO;
                reconcile(provision, &driver).await;
            }
            refresh(&commander, &driver).await;
        }
        drop(commander);
        tokio::time::sleep(REFRESH).await;
        since_reconcile += REFRESH;
    }
}

async fn reconcile(provision: &Provision, driver: &Arc<Driver>) {
    match driver.reconcile().await {
        Ok(report) => {
            *provision.orphans.lock().unwrap_or_else(|e| e.into_inner()) =
                report.orphans.iter().map(|vm| vm.id.clone()).collect();
            if !report.orphans.is_empty() {
                tracing::info!(
                    count = report.orphans.len(),
                    "Boat VMs labelled for this construct have no record; left alone"
                );
            }
            for id in report.resume {
                spawn_run(driver.clone(), id);
            }
        }
        Err(error) => tracing::warn!("Boat reconcile failed: {error}"),
    }
}

async fn refresh(commander: &Arc<Commander>, driver: &Arc<Driver>) {
    let live = driver.ledger.lock().unwrap_or_else(|e| e.into_inner()).live();
    let Ok(live) = live else { return };
    let guard = driver
        .ledger
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .guard(BOAT)
        .unwrap_or_default();
    for intent in live
        .iter()
        .filter(|intent| intent.op.is_none() && intent.provider_id.is_some())
    {
        if let Err(error) = driver.refresh(&intent.id).await {
            tracing::debug!(intent = intent.id, "refreshing a Boat machine: {error}");
        }
        if guard.auto_extend {
            let _ = driver.keep_alive(&intent.id, guard.ttl_max_secs).await;
        }
    }
    commander.fleet().touch();
}

fn spawn_run(driver: Arc<Driver>, id: String) {
    tokio::spawn(async move {
        if let Err(error) = driver.run(&id).await {
            tracing::warn!(intent = id, "a Boat machine didn't reach ready: {error}");
        }
    });
}

/// Runs a stop, resume, drain or delete in the background, recording a failure on the machine.
fn spawn_op<F>(driver: Arc<Driver>, id: String, op: F)
where
    F: for<'a> FnOnce(
            &'a Driver,
            &'a str,
        ) -> BoxFuture<'a, Result<Intent, ftll_provision::drive::DriveError>>
        + Send
        + 'static,
{
    tokio::spawn(async move {
        if let Err(error) = op(&driver, &id).await {
            tracing::warn!(intent = id, "a Boat machine operation failed: {error}");
            let _ =
                driver
                    .ledger
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .fail(&id, &error.to_string(), now());
        }
    });
}

struct LivePinner(Arc<Mutex<Arc<dyn Pinner>>>);

impl Pinner for LivePinner {
    fn pins(&self) -> BoxFuture<'_, Result<ftll_provision::bootstrap::Pins, String>> {
        let pinner = self.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
        Box::pin(async move { pinner.pins().await })
    }
}

/// The commander's side of a rented machine.
struct CommanderFleet {
    commander: Weak<Commander>,
}

impl CommanderFleet {
    fn commander(&self) -> Result<Arc<Commander>, String> {
        self.commander
            .upgrade()
            .ok_or_else(|| "the construct is stopping".to_owned())
    }
}

/// The machine a rented machine's satellite registers as: the name it joined with.
pub fn machine_of(intent: &Intent) -> MachineId {
    MachineId(intent.satellite().to_owned())
}

impl Fleet for CommanderFleet {
    fn pair<'a>(&'a self, intent: &'a Intent) -> BoxFuture<'a, Result<PairingLink, String>> {
        Box::pin(async move {
            let commander = self.commander()?;
            // The roles chosen ride the pairing (F1): the commander writes them as the machine's
            // own settings when it first registers, before placement ever sees it.
            let duties = intent
                .duties
                .iter()
                .map(|duty| {
                    serde_json::from_value::<ftll_protocol::fleet::Duty>(serde_json::Value::String(
                        duty.clone(),
                    ))
                    .map_err(|_| format!("{duty:?} isn't a role a machine can take"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let pairing = commander
                .trust()
                .pair_with(
                    &Identity::Owner { role: Role::Client },
                    Role::Satellite,
                    Vec::new(),
                    Some(PAIRING_TTL_SECS),
                    None,
                    None,
                    Some(duties),
                )
                .map_err(|error| format!("Couldn't make a pairing link: {}", error.message))?;
            Ok(PairingLink::new(pairing.link))
        })
    }

    fn view<'a>(&'a self, intent: &'a Intent) -> BoxFuture<'a, FleetView> {
        Box::pin(async move {
            let Ok(commander) = self.commander() else {
                return FleetView {
                    machine: None,
                    health: Health::Offline,
                    busy: 0,
                };
            };
            let id = machine_of(intent);
            let wanted = id.clone();
            let label = (intent.machine.is_none() && intent.spec.satellite.is_some())
                .then(|| intent.spec.name.clone());
            let (machine, builds) = commander
                .with(move |inner| {
                    let core = &mut inner.core;
                    let machine = core.machines().into_iter().find(|m| m.id == wanted);
                    if let Some(label) = label
                        && machine.as_ref().is_some_and(|m| m.label.is_none())
                        && let Err(error) = core.rename(&wanted, Some(label), now())
                    {
                        tracing::warn!(%error, "couldn't name a new Boat machine");
                    }
                    let builds = crate::build::queue::busy(core.conn())
                        .unwrap_or_default()
                        .into_iter()
                        .find(|(host, _)| host == &wanted)
                        .map_or(0, |(_, n)| n);
                    (machine, builds)
                })
                .await;
            let Some(machine) = machine else {
                return FleetView {
                    machine: None,
                    health: Health::Pending,
                    busy: 0,
                };
            };
            let busy = machine.load.as_ref().map_or(0, |load| load.running_runs) + builds;
            let health = if !commander.is_online(&id) {
                Health::Offline
            } else {
                let opencode = ftll_provision::pin::opencode().0;
                let backend = commander.fleet().backend_of(&id);
                let ours = machine.software.contains(env!("CARGO_PKG_VERSION"));
                match backend {
                    Some(backend)
                        if backend.healthy
                            && backend.version.as_deref() == Some(opencode.as_str())
                            && ours =>
                    {
                        Health::Healthy
                    }
                    // Registered, but not answering yet or not the versions installed.
                    None => Health::Registered,
                    Some(_) => Health::Degraded,
                }
            };
            FleetView {
                machine: Some(id.0),
                health,
                busy,
            }
        })
    }

    fn cordon<'a>(&'a self, machine: &'a str, on: bool) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let commander = self.commander()?;
            // F1's `fleet.cordon`: no new thread, build or lease goes there; running work finishes.
            let set = ftll_protocol::settings::Command::Set {
                key: ftll_protocol::fleet::CORDON.to_owned(),
                level: ftll_protocol::settings::Level::Machine {
                    machine: MachineId(machine.to_owned()),
                },
                value: Some(serde_json::Value::Bool(on)),
                expect: None,
            };
            let id = ftll_protocol::RequestId(format!("provision-cordon-{machine}-{}", now()));
            crate::settings::command(&commander, id, set)
                .await
                .map(drop)
                .map_err(|error| format!("Couldn't change {machine}'s cordon: {}", error.message))
        })
    }

    fn forget<'a>(&'a self, machine: &'a str) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let commander = self.commander()?;
            let trust = commander.trust().clone();
            let name = machine.to_owned();
            tokio::task::spawn_blocking(move || {
                let devices = trust.list().map_err(|error| error.message)?;
                for device in devices
                    .iter()
                    .filter(|device| device.role == Role::Satellite && device.name == name)
                {
                    trust.revoke(&device.id).map_err(|error| error.message)?;
                }
                Ok::<_, String>(())
            })
            .await
            .map_err(|error| error.to_string())?
        })
    }
}

// ---- commands ----

fn guard_of(wire: &wire::Guard) -> Result<Guard, RpcError> {
    let sizes = wire
        .sizes
        .iter()
        .map(|size| Size::parse(size).ok_or_else(|| refused(format!("{size:?} isn't a Boat size"))))
        .collect::<Result<Vec<_>, _>>()?;
    if wire.ttl_default_secs == 0
        || wire.ttl_default_secs > wire.ttl_max_secs
        || wire.ttl_max_secs > guard::PROVIDER_TTL_MAX_SECS
    {
        return Err(refused(
            "the auto-stop default must be above zero and at most the maximum, which is at most 30 days",
        ));
    }
    if wire.max_running > 100 {
        return Err(refused("at most 100 machines running at once"));
    }
    Ok(Guard {
        ttl_default_secs: wire.ttl_default_secs,
        ttl_max_secs: wire.ttl_max_secs,
        auto_extend: wire.auto_extend,
        sizes,
        max_running: wire.max_running,
        monthly_cap_micro_dollars: wire.monthly_cap_micro_dollars,
    })
}

fn wire_guard(guard: &Guard) -> wire::Guard {
    wire::Guard {
        ttl_default_secs: guard.ttl_default_secs,
        ttl_max_secs: guard.ttl_max_secs,
        auto_extend: guard.auto_extend,
        sizes: guard.sizes.iter().map(|size| size.as_str().to_owned()).collect(),
        max_running: guard.max_running,
        monthly_cap_micro_dollars: guard.monthly_cap_micro_dollars,
    }
}

fn rented(ledger: &Ledger, intent: &Intent, at: i64) -> Result<wire::Rented, RpcError> {
    let spend = ledger.machine_spent(intent, at).map_err(internal)?;
    Ok(wire::Rented {
        id: intent.id.clone(),
        provider: intent.provider.clone(),
        name: intent.spec.name.clone(),
        size: intent.spec.size.as_str().to_owned(),
        duties: intent.duties.clone(),
        provider_id: intent.provider_id.clone(),
        provider_state: intent.provider_state.as_str().to_owned(),
        provider_status: intent.provider_status.clone(),
        health: intent.health.as_str().to_owned(),
        op: intent.op.map(|op| op.as_str().to_owned()),
        machine: intent.machine.clone().map(MachineId),
        error: intent.error.clone(),
        stops_at: intent.stops_at,
        cost_micro_dollars: spend.total,
        session_micro_dollars: spend.session,
        created_at: intent.created_at,
        ready: intent.is_ready(),
    })
}

/// Boat's connection and every rented machine, for the fleet snapshot.
pub async fn rent(commander: &Arc<Commander>) -> Result<wire::Rent, RpcError> {
    let (mut providers, machines) = match status(commander, Vec::new()).await? {
        Reply::Status {
            providers, machines, ..
        } => (providers, machines),
        _ => unreachable!("status answers a status"),
    };
    Ok(wire::Rent {
        provider: providers.remove(0),
        machines,
    })
}

async fn status(commander: &Arc<Commander>, orphans: Vec<String>) -> Result<Reply, RpcError> {
    let provision = commander.provision();
    let store = commander.secrets();
    let vault = tokio::task::spawn_blocking(move || store.status())
        .await
        .map_err(internal)?;
    let ledger = provision.ledger.lock().unwrap_or_else(|e| e.into_inner());
    let at = now();
    let connected = ledger.connected(BOAT).map_err(internal)?;
    let guard = ledger.guard(BOAT).map_err(internal)?;
    let spent = ledger.spent(at).map_err(internal)?;
    let provider = wire::Provider {
        name: BOAT.into(),
        connected: connected.is_some(),
        reference: connected.as_ref().map(|c| c.secret.to_string()),
        account: connected.as_ref().and_then(|c| c.account.clone()),
        scope: connected.as_ref().and_then(|c| c.scope.clone()),
        vault: ftll_secrets::SecretError::from_status(vault).map(|error| error.to_string()),
        guard: wire_guard(&guard),
        spent_micro_dollars: spent,
        warn: guard::warns(&guard, spent),
    };
    let machines = ledger
        .live()
        .map_err(internal)?
        .iter()
        .take(wire::MAX_LISTED)
        .map(|intent| rented(&ledger, intent, at))
        .collect::<Result<_, _>>()?;
    Ok(Reply::Status {
        providers: vec![provider],
        machines,
        orphans,
    })
}

fn one(provision: &Provision, id: &str) -> Result<wire::Rented, RpcError> {
    let ledger = provision.ledger.lock().unwrap_or_else(|e| e.into_inner());
    let intent = ledger
        .get(id)
        .map_err(internal)?
        .ok_or_else(|| RpcError::new(ErrorCode::NotFound, format!("no rented machine {id}")))?;
    rented(&ledger, &intent, now())
}

fn check_provider(provider: &str) -> Result<(), RpcError> {
    if wire::PROVIDERS.contains(&provider) {
        Ok(())
    } else {
        Err(refused(format!(
            "FTLL can't rent from {provider:?}; it rents from Boat"
        )))
    }
}

/// Answers one `provision.*` command.
pub async fn command(
    commander: &Arc<Commander>,
    request_id: ftll_protocol::RequestId,
    command: Command,
) -> Result<ftll_protocol::Reply, RpcError> {
    if let Some(provider) = command.provider() {
        check_provider(provider)?;
    }
    let provision = commander.provision();
    let parts = provision.parts()?;
    let reply = match command {
        Command::Status => {
            let orphans = provision.orphans();
            status(commander, orphans).await?
        }
        Command::Connect { key, .. } => {
            let value = ftll_secrets::SecretValue::new(key.expose());
            drop(key);
            parts.connector.connect(value).await.map_err(refused)?;
            reconcile(provision, &parts.driver).await;
            {
                let orphans = provision.orphans();
                status(commander, orphans).await?
            }
        }
        Command::Disconnect { .. } => {
            let gone = parts.connector.disconnect().await.map_err(refused)?;
            Reply::Disconnected {
                remaining: u32::try_from(gone.remaining.len()).unwrap_or(u32::MAX),
                message: gone.message(),
            }
        }
        Command::SetGuard { guard, .. } => {
            let guard = guard_of(&guard)?;
            provision
                .ledger
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .set_guard(BOAT, &guard)
                .map_err(internal)?;
            {
                let orphans = provision.orphans();
                status(commander, orphans).await?
            }
        }
        Command::Add {
            name,
            size,
            ttl_secs,
            duties,
            ..
        } => {
            let size = Size::parse(&size).ok_or_else(|| refused(format!("{size:?} isn't a Boat size")))?;
            for duty in &duties {
                if !["threads", "builds", "devices"].contains(&duty.as_str()) {
                    return Err(refused(format!(
                        "{duty:?} isn't a role a Boat machine can take: threads, builds or devices (Android). Boat machines are Linux; they never host iOS or macOS."
                    )));
                }
            }
            if name.as_deref().is_some_and(|n| !wire::valid_name(n)) {
                return Err(refused(format!(
                    "Use 1 to {} lowercase letters, digits or hyphens. Start and end with a letter or digit.",
                    wire::MAX_NAME
                )));
            }
            if request_id.0.is_empty() || request_id.0.len() > 256 {
                return Err(refused("The request id must be 1 to 256 bytes."));
            }
            let request = Request {
                provider: BOAT.into(),
                size,
                ttl_secs,
                duties,
                name,
            };
            let driver = parts.driver.clone();
            let (intent, created) =
                tokio::task::spawn_blocking(move || driver.record_once(&request, &request_id.0))
                    .await
                    .map_err(internal)?
                    .map_err(refused)?;
            if created {
                spawn_run(parts.driver.clone(), intent.id.clone());
            }
            Reply::Machine {
                machine: Box::new(one(provision, &intent.id)?),
            }
        }
        Command::Cancel { id } => {
            parts.driver.request_cancel(&id).map_err(refused)?;
            let machine = Box::new(one(provision, &id)?);
            let driver = parts.driver.clone();
            tokio::spawn(async move {
                if let Err(error) = driver.finish_cancel(&id).await {
                    tracing::warn!(intent = id, "couldn't cancel Boat setup: {error}");
                }
            });
            Reply::Machine { machine }
        }
        Command::Retry { id } => {
            one(provision, &id)?;
            spawn_run(parts.driver.clone(), id.clone());
            Reply::Machine {
                machine: Box::new(one(provision, &id)?),
            }
        }
        Command::Stop { id } => {
            one(provision, &id)?;
            spawn_op(parts.driver.clone(), id.clone(), |d, id| Box::pin(d.stop(id)));
            Reply::Machine {
                machine: Box::new(one(provision, &id)?),
            }
        }
        Command::Resume { id } => {
            one(provision, &id)?;
            spawn_op(parts.driver.clone(), id.clone(), |d, id| Box::pin(d.resume(id)));
            Reply::Machine {
                machine: Box::new(one(provision, &id)?),
            }
        }
        Command::Drain { id, then } => {
            one(provision, &id)?;
            let then = match then {
                wire::After::Stop => AfterDrain::Stop,
                wire::After::Delete => AfterDrain::Delete,
            };
            spawn_op(parts.driver.clone(), id.clone(), move |d, id| {
                Box::pin(d.drain(id, then))
            });
            Reply::Machine {
                machine: Box::new(one(provision, &id)?),
            }
        }
        Command::Delete { id } => {
            one(provision, &id)?;
            spawn_op(parts.driver.clone(), id.clone(), |d, id| Box::pin(d.delete(id)));
            Reply::Machine {
                machine: Box::new(one(provision, &id)?),
            }
        }
    };
    commander.fleet().touch();
    Ok(ftll_protocol::Reply::Provision(reply))
}
