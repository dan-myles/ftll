//! The crate's integration tests, in one binary. Add a module here, not a file under `tests/`.
//!
//! Every test runs against [`MockProvider`] or a fake Boat on loopback: nothing here has a real
//! key, makes a real VM or costs anything. Tokio's clock is paused, so the driver's backoff waits
//! take no wall-clock time.

mod boat_http;
mod bootstrap;
mod guardrails;
mod leaks;
mod lifecycle;
mod recovery;

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use ftll_provision::boat::KeySource;
use ftll_provision::bootstrap::{Artifact, Check, PairingLink, Pins};
use ftll_provision::connect::Connector;
use ftll_provision::drive::{Driver, Fleet, FleetView, Patience, Pinner};
use ftll_provision::ledger::{Health, Intent, Ledger, Request};
use ftll_provision::mock::MockProvider;
use ftll_provision::provider::{BoxFuture, MachineProvider, Size};
use ftll_provision::secret::{MemoryStore, SecretValue};

pub const COMMANDER: &str = "cmdr-test";
/// A fake key. Every leak test looks for this string.
pub const CANARY: &str = "boat_CANARY0123456789abcdefLEAK";

/// The commander's side, faked: pairing mints a link per intent, and a paired satellite reports
/// whatever health the test sets (healthy by default, once paired).
#[derive(Default)]
pub struct FakeFleet {
    pub paired: Mutex<Vec<String>>,
    pub health: Mutex<HashMap<String, Health>>,
    pub busy: Mutex<HashMap<String, u32>>,
    pub cordoned: Mutex<Vec<(String, bool)>>,
    pub forgotten: Mutex<Vec<String>>,
}

impl FakeFleet {
    pub fn set_health(&self, intent: &str, health: Health) {
        self.health.lock().unwrap().insert(intent.to_owned(), health);
    }

    pub fn set_busy(&self, intent: &str, busy: u32) {
        self.busy.lock().unwrap().insert(intent.to_owned(), busy);
    }
}

pub fn machine_of(intent: &str) -> String {
    format!("machine-{intent}")
}

impl Fleet for FakeFleet {
    fn pair<'a>(&'a self, intent: &'a Intent) -> BoxFuture<'a, Result<PairingLink, String>> {
        Box::pin(async move {
            self.paired.lock().unwrap().push(intent.id.clone());
            Ok(PairingLink::new(format!("ftll://pair/one-use-{}", intent.id)))
        })
    }

    fn view<'a>(&'a self, intent: &'a Intent) -> BoxFuture<'a, FleetView> {
        Box::pin(async move {
            let paired = self.paired.lock().unwrap().contains(&intent.id);
            let health = self
                .health
                .lock()
                .unwrap()
                .get(&intent.id)
                .copied()
                .unwrap_or(if paired { Health::Healthy } else { Health::Pending });
            FleetView {
                machine: paired.then(|| machine_of(&intent.id)),
                health,
                busy: self.busy.lock().unwrap().get(&intent.id).copied().unwrap_or(0),
            }
        })
    }

    fn cordon<'a>(&'a self, machine: &'a str, on: bool) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            self.cordoned.lock().unwrap().push((machine.to_owned(), on));
            Ok(())
        })
    }

    fn forget<'a>(&'a self, machine: &'a str) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            self.forgotten.lock().unwrap().push(machine.to_owned());
            Ok(())
        })
    }
}

/// The verified release, faked; `refuse` stands for a release whose signature didn't check.
#[derive(Default)]
pub struct FakePinner {
    pub refuse: Mutex<Option<String>>,
}

pub fn pins() -> Pins {
    Pins {
        ftll_version: "v0.1.0".into(),
        ftll: Artifact {
            url: "https://github.com/dan-myles/ftll/releases/download/v0.1.0/ftll-x86_64-unknown-linux-gnu.tar.gz"
                .into(),
            check: Check::Sha256("0".repeat(64)),
        },
        opencode_version: "2.4.6".into(),
        opencode: Artifact {
            url: "https://registry.npmjs.org/@opencode/cli-linux-x64/-/cli-linux-x64-2.4.6.tgz".into(),
            check: Check::Sha512Integrity(
                "sha512-yTgIhVV52NAgbbRQZ+p/Y7nhGIXLuqJQXjE6LpVXjll77YsjFdpOrx1wXWHfswXoZHnwpY4MEKf5Kz40eBBU6g==".into(),
            ),
        },
        protocols: "=https".into(),
    }
}

impl Pinner for FakePinner {
    fn pins(&self) -> BoxFuture<'_, Result<Pins, String>> {
        Box::pin(async move {
            match self.refuse.lock().unwrap().clone() {
                Some(why) => Err(why),
                None => Ok(pins()),
            }
        })
    }
}

/// A commander's provisioning parts around one ledger, as a commander process would hold them.
pub struct Rig {
    pub provider: MockProvider,
    pub ledger: Arc<Mutex<Ledger>>,
    pub fleet: Arc<FakeFleet>,
    pub pinner: Arc<FakePinner>,
    pub store: Arc<MemoryStore>,
    pub clock: Arc<AtomicI64>,
    pub driver: Driver,
}

/// 2026-12-15T00:00:00Z.
pub const T0: i64 = 1_797_292_800_000;

impl Rig {
    pub fn new(provider: MockProvider, ledger: Ledger) -> Self {
        Self::with(
            provider,
            Arc::new(Mutex::new(ledger)),
            Arc::new(MemoryStore::default()),
        )
    }

    pub fn with(provider: MockProvider, ledger: Arc<Mutex<Ledger>>, store: Arc<MemoryStore>) -> Self {
        let fleet = Arc::new(FakeFleet::default());
        let pinner = Arc::new(FakePinner::default());
        let clock = Arc::new(AtomicI64::new(T0));
        let mut driver = Driver::new(
            Arc::new(provider.clone()),
            ledger.clone(),
            fleet.clone(),
            pinner.clone(),
            COMMANDER.into(),
        );
        let tick = clock.clone();
        driver.clock = Arc::new(move || tick.load(Ordering::SeqCst));
        driver.patience = Patience::default();
        Self {
            provider,
            ledger,
            fleet,
            pinner,
            store,
            clock,
            driver,
        }
    }

    pub fn connector(&self) -> Connector {
        let provider = self.provider.clone();
        let tick = self.clock.clone();
        Connector {
            provider: "boat",
            store: self.store.clone(),
            ledger: self.ledger.clone(),
            make: Arc::new(move |_key: KeySource| Arc::new(provider.clone()) as Arc<dyn MachineProvider>),
            clock: Arc::new(move || tick.load(Ordering::SeqCst)),
        }
    }

    pub async fn connect(&self) {
        self.connector()
            .connect(SecretValue::new(CANARY))
            .await
            .expect("connects");
    }

    pub fn advance_ms(&self, ms: i64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
    }

    pub fn intent(&self, id: &str) -> Intent {
        self.ledger.lock().unwrap().get(id).unwrap().expect("intent")
    }
}

pub fn request(size: Size) -> Request {
    Request {
        provider: "boat".into(),
        size,
        ttl_secs: None,
        duties: vec!["builds".into()],
        name: "boat-test".into(),
    }
}
