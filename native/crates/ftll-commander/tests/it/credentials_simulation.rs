//! Deterministic simulation of accounts (`docs/BYOK.md`): the commander's vault (its real
//! functions on its real core) and three satellites running their real reconciliation
//! (`ftll_satellite::credentials`) against a credential store that behaves as OpenCode 2.4.6's
//! does. Accounts are added (and the request repeated), signed in on a machine (and the hand-up
//! repeated), activated, limited, removed; pushes are lost before or after the satellite applied
//! them; links drop; OpenCode refreshes tokens on several machines at once; logins break;
//! satellites and the commander restart; a machine is revoked. One seed is one exact history.
//!
//! Invariants, once every machine left is back and quiet: each machine holds exactly one copy of
//! each account in its scope, with the vault's value, and none of any other; the copy agents use
//! for a provider is the one the vault says; a revoked machine holds no FTLL copy; a login handed
//! up is kept once (a repeat is the same account) and is gone from its machine afterwards; versions
//! only go up; and no value is in any byte of the commander's database.
//!
//! `FTLL_SIM_SEEDS` (300 by default: each seed opens a commander's database and reopens it on
//! restarts, as the hub simulation does), `FTLL_SIM_FIRST`, `FTLL_SIM_SEED` (one seed, printing its
//! history) and `FTLL_SIM_THREADS` as in the other simulations.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use ftll_backend::{CredentialAnswer, CredentialOp, SignInOutcome, SignInStep, StoredCredential};
use ftll_commander::Core;
use ftll_commander::credentials::{store, vault};
use ftll_commander::loadout::seal::Sealer;
use ftll_protocol::credential::{
    self, AccountId, Applied, Kind, Push, Reply as CReply, Scope, Secret, Uplink, Value, Where,
};
use ftll_protocol::machine::{Load, Registration};
use ftll_protocol::{LogId, MachineId, Reply, RequestId};
use ftll_satellite::credentials::{Credentials, Store, Up};
use ftll_satellite::loadout::BoxFuture;

/// Actions per random history.
const STEPS: usize = 120;
const MACHINES: usize = 3;
const INTEGRATIONS: [&str; 2] = ["anthropic", "openai"];

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn percent(&mut self, p: usize) -> bool {
        self.below(100) < p
    }
}

fn machine(index: usize) -> MachineId {
    MachineId(format!("m{index}"))
}

/// One machine's OpenCode credential store, with OpenCode 2.4.6's semantics. It outlives the
/// satellite process, as OpenCode's own store does.
#[derive(Default)]
struct Opencode {
    credentials: Mutex<Vec<StoredCredential>>,
    broken: Mutex<BTreeMap<String, String>>,
}

impl Store for Opencode {
    #[cfg(unix)]
    fn revoke(&self, _: BTreeSet<String>) -> BoxFuture<'_, ()> {
        panic!("no proxy runs in the credential store simulation")
    }

    #[cfg(unix)]
    fn alias_models(&self) -> BoxFuture<'_, Result<BTreeSet<String>, String>> {
        panic!("no aliases in the credential store simulation")
    }

    fn op(&self, op: CredentialOp) -> BoxFuture<'_, Result<CredentialAnswer, String>> {
        let answer = match op {
            CredentialOp::List => Ok(CredentialAnswer::List(self.credentials.lock().unwrap().clone())),
            CredentialOp::Create {
                id,
                integration,
                label,
                value,
                activate,
            } => {
                let mut all = self.credentials.lock().unwrap();
                if all.iter().any(|c| c.id == id) {
                    Err(format!("HTTP 409: {id} exists"))
                } else {
                    let first = !all.iter().any(|c| c.integration == integration);
                    if activate || first {
                        for other in all.iter_mut().filter(|c| c.integration == integration) {
                            other.active = false;
                        }
                    }
                    all.push(StoredCredential {
                        id,
                        integration,
                        label,
                        active: activate || first,
                        value,
                    });
                    Ok(CredentialAnswer::Done)
                }
            }
            CredentialOp::Delete { id } => {
                let mut all = self.credentials.lock().unwrap();
                if let Some(at) = all.iter().position(|c| c.id == id) {
                    let gone = all.remove(at);
                    if gone.active
                        && let Some(next) = all.iter_mut().find(|c| c.integration == gone.integration)
                    {
                        next.active = true;
                    }
                }
                Ok(CredentialAnswer::Done)
            }
            CredentialOp::Activate { id } => {
                let mut all = self.credentials.lock().unwrap();
                if let Some(integration) = all.iter().find(|c| c.id == id).map(|c| c.integration.clone()) {
                    for c in all.iter_mut().filter(|c| c.integration == integration) {
                        c.active = c.id == id;
                    }
                }
                Ok(CredentialAnswer::Done)
            }
            CredentialOp::Relabel { id, label } => {
                if let Some(c) = self.credentials.lock().unwrap().iter_mut().find(|c| c.id == id) {
                    c.label = label;
                }
                Ok(CredentialAnswer::Done)
            }
            CredentialOp::Problems { .. } => {
                Ok(CredentialAnswer::Problems(self.broken.lock().unwrap().clone()))
            }
            CredentialOp::Usage { .. } => Ok(CredentialAnswer::Usage(Vec::new())),
            CredentialOp::Known { .. } => Ok(CredentialAnswer::Known(false)),
            CredentialOp::Check { .. } => Ok(CredentialAnswer::Check(credential::Check::Accepted {
                models: vec![],
            })),
        };
        Box::pin(async move { answer })
    }

    fn sign_in(&self, _step: SignInStep) -> BoxFuture<'_, Result<SignInOutcome, String>> {
        Box::pin(async { Err("no sign-ins in the simulation".to_owned()) })
    }
}

/// The commander side: its core, sealer and which machines are linked.
struct Hub {
    core: Option<Core>,
    sealer: Sealer,
    online: [bool; MACHINES],
    revoked: [bool; MACHINES],
    trace: Vec<String>,
    violations: Vec<String>,
    /// Each refreshed token set, by the one it was refreshed from: a provider honours a refresh
    /// only from the token it last issued, so the vault may take a refresh only if it descends
    /// from the value the vault holds.
    parents: BTreeMap<String, String>,
}

impl Hub {
    /// Whether `value` was refreshed, directly or not, from `from`.
    fn descends(&self, value: &str, from: &str) -> bool {
        let mut at = value;
        for _ in 0..1_000 {
            match self.parents.get(at) {
                Some(parent) if parent == from => return true,
                Some(parent) => at = parent,
                None => return false,
            }
        }
        false
    }

    fn core(&mut self) -> &mut Core {
        self.core.as_mut().expect("the construct is open")
    }
}

/// A satellite's uplink: answered by the commander's real vault functions, while linked.
struct SimUp {
    hub: Arc<Mutex<Hub>>,
    index: usize,
    now: Arc<AtomicU64>,
}

impl Up for SimUp {
    fn up(&self, uplink: Uplink) -> BoxFuture<'_, Result<Reply, String>> {
        let answer = (|| {
            let mut hub = self.hub.lock().unwrap();
            if !hub.online[self.index] || hub.revoked[self.index] {
                return Err("the construct is unreachable".to_owned());
            }
            let now = self.now.fetch_add(1, Ordering::SeqCst) as i64;
            let from = machine(self.index);
            match uplink {
                Uplink::Rotated {
                    id,
                    base_version,
                    value,
                } => {
                    let info = value.check()?;
                    let sealed =
                        ftll_commander::credentials::seal(&hub.sealer, &id, &value).map_err(|e| e.message)?;
                    hub.trace.push(format!(
                        "m{} sends {id} refreshed from v{base_version}",
                        self.index
                    ));
                    let held = vault::rows(hub.core())
                        .ok()
                        .and_then(|rows| rows.get(&id).cloned())
                        .and_then(|row| ftll_commander::credentials::open(&hub.sealer, &row).ok());
                    let taken = vault::rotate(hub.core(), &from, &id, base_version, sealed, &info, now)
                        .map_err(|e| e.message)?;
                    if taken.1
                        && let Some(held) = held
                        && !hub.descends(value.expose(), held.expose())
                    {
                        hub.violations.push(format!(
                            "the vault took a refresh of {id} that doesn't descend from its token"
                        ));
                    }
                    Ok(taken.0)
                }
                Uplink::Broken { id, version, reason } => {
                    hub.trace
                        .push(format!("m{} says {id} v{version} is broken", self.index));
                    vault::broken(hub.core(), &from, &id, version, &reason, now)
                        .map(|_| Reply::Accepted)
                        .map_err(|e| e.message)
                }
                Uplink::Captured { .. } => Err("captures are driven by the simulation".to_owned()),
                Uplink::Used { used } => vault::used(hub.core(), &from, &used, now)
                    .map(|()| Reply::Accepted)
                    .map_err(|e| e.message),
            }
        })();
        Box::pin(async move { answer })
    }
}

struct Satellite {
    opencode: Arc<Opencode>,
    credentials: Arc<Credentials>,
    /// Local logins it handed up, by their local id.
    handed: BTreeSet<String>,
}

struct Sim {
    rng: Rng,
    seed: u64,
    dir: tempfile::TempDir,
    hub: Arc<Mutex<Hub>>,
    now: Arc<AtomicU64>,
    runtime: tokio::runtime::Runtime,
    satellites: Vec<Satellite>,
    /// Every value this history made, to look for in the database.
    values: Vec<String>,
    /// Each login handed up (machine, local id) and the account it became.
    captured: BTreeMap<(usize, String), AccountId>,
    /// Accounts the simulation removed.
    removed: BTreeSet<AccountId>,
    versions: BTreeMap<AccountId, u64>,
    counter: u64,
}

fn registration(index: usize) -> Registration {
    Registration {
        machine: machine(index),
        log: LogId(format!("log-m{index}")),
        os: "sim".into(),
        arch: "sim".into(),
        software: "ftll sim".into(),
        load: Load::default(),
        backend: None,
        labels: Vec::new(),
        fleet: None,
    }
}

impl Sim {
    fn new(seed: u64) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path()).unwrap();
        let hub = Arc::new(Mutex::new(Hub {
            core: Some(core),
            sealer: Sealer::from_bytes(&[7u8; 32]).unwrap(),
            online: [false; MACHINES],
            revoked: [false; MACHINES],
            trace: Vec::new(),
            violations: Vec::new(),
            parents: BTreeMap::new(),
        }));
        let now = Arc::new(AtomicU64::new(1_000));
        let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let mut sim = Self {
            rng: Rng(seed),
            seed,
            dir,
            hub: hub.clone(),
            now: now.clone(),
            runtime,
            satellites: Vec::new(),
            values: Vec::new(),
            captured: BTreeMap::new(),
            removed: BTreeSet::new(),
            versions: BTreeMap::new(),
            counter: 0,
        };
        for index in 0..MACHINES {
            let opencode = Arc::new(Opencode::default());
            let credentials = sim.credentials_for(index, &opencode);
            sim.satellites.push(Satellite {
                opencode,
                credentials,
                handed: BTreeSet::new(),
            });
            sim.link(index);
        }
        sim
    }

    fn credentials_for(&self, index: usize, opencode: &Arc<Opencode>) -> Arc<Credentials> {
        Credentials::with_up(
            machine(index),
            opencode.clone(),
            None,
            Arc::new(SimUp {
                hub: self.hub.clone(),
                index,
                now: self.now.clone(),
            }),
            Arc::default(),
        )
    }

    fn now(&self) -> i64 {
        self.now.fetch_add(1, Ordering::SeqCst) as i64
    }

    fn trace(&self, line: String) {
        self.hub.lock().unwrap().trace.push(line);
    }

    fn violation(&self, line: String) {
        self.hub.lock().unwrap().violations.push(line);
    }

    fn next(&mut self) -> u64 {
        self.counter += 1;
        self.counter
    }

    fn link(&mut self, index: usize) {
        let mut hub = self.hub.lock().unwrap();
        if hub.revoked[index] || hub.online[index] {
            return;
        }
        let now = self.now.fetch_add(1, Ordering::SeqCst) as i64;
        match hub.core().register(registration(index), format!("m{index}"), now) {
            Ok(_) => {
                hub.online[index] = true;
                hub.trace.push(format!("m{index} links"));
            }
            Err(error) => hub
                .violations
                .push(format!("m{index} could not register: {error}")),
        }
    }

    fn rows(&self) -> BTreeMap<AccountId, store::Row> {
        let mut hub = self.hub.lock().unwrap();
        vault::rows(hub.core()).unwrap()
    }

    fn some_account(&mut self) -> Option<AccountId> {
        let rows: Vec<AccountId> = self.rows().into_keys().collect();
        (!rows.is_empty()).then(|| rows[self.rng.below(rows.len())].clone())
    }

    fn scope(&mut self) -> Scope {
        if self.rng.percent(60) {
            return Scope::All;
        }
        let mut machines: Vec<MachineId> = (0..MACHINES)
            .filter(|_| self.rng.percent(50))
            .map(machine)
            .collect();
        if machines.is_empty() {
            machines.push(machine(self.rng.below(MACHINES)));
        }
        Scope::Machines { machines }
    }

    fn add_key(&mut self) {
        let n = self.next();
        let key = format!("sk-sim-{}-{n}", self.seed);
        self.values.push(key.clone());
        let id = AccountId(format!("acc_k{n}"));
        let value = Value::key(&key);
        let integration = INTEGRATIONS[self.rng.below(INTEGRATIONS.len())].to_owned();
        let scope = self.scope();
        let request = RequestId(format!("add-{n}"));
        let repeat = self.rng.percent(20);
        let now = self.now();
        let mut hub = self.hub.lock().unwrap();
        let sealed = ftll_commander::credentials::seal(&hub.sealer, &id, &value).unwrap();
        let row = store::Row {
            id: id.clone(),
            integration: integration.clone(),
            method: None,
            label: format!("key {n}"),
            kind: Kind::Key,
            scope: scope.clone(),
            sealed,
            version: 1,
            state: credential::State::Ok,
            expires_at: None,
            endpoint: None,
            origin: None,
            created_at: now,
            updated_at: now,
            last_used_at: None,
        };
        hub.trace.push(format!("add {id} for {integration} to {scope:?}"));
        let first = vault::add(hub.core(), &request, row.clone(), &[]);
        if repeat {
            let again = vault::add(hub.core(), &request, row, &[]);
            match (&first, &again) {
                (Ok((a, _)), Ok((b, false))) if a == b => {}
                other => hub
                    .violations
                    .push(format!("a repeat of {request} answered differently: {other:?}")),
            }
        }
        drop(hub);
        if first.is_ok() {
            self.versions.insert(id, 1);
        }
    }

    /// A sign-in finishes on machine `index`: OpenCode keeps the login, and the satellite hands it
    /// up (sometimes twice, as a retry after a lost answer would).
    fn capture(&mut self, index: usize) {
        if !self.hub.lock().unwrap().online[index] {
            return;
        }
        let n = self.next();
        let local = format!("cred_{n}");
        let refresh = format!("rt-sim-{}-{n}", self.seed);
        self.values.push(refresh.clone());
        let json = serde_json::json!({"type": "oauth", "methodID": "device", "refresh": refresh, "access": format!("at-{n}"), "expires": 9});
        let value = Value(Secret::new(json.to_string()));
        let integration = INTEGRATIONS[self.rng.below(INTEGRATIONS.len())].to_owned();
        self.satellites[index]
            .opencode
            .credentials
            .lock()
            .unwrap()
            .push(StoredCredential {
                id: local.clone(),
                integration: integration.clone(),
                label: "Signed in".into(),
                active: false,
                value: value.clone(),
            });
        let times = if self.rng.percent(25) { 2 } else { 1 };
        let scope = self.scope();
        for _ in 0..times {
            let account = AccountId(format!("acc_c{}", self.next()));
            let now = self.now();
            let mut hub = self.hub.lock().unwrap();
            let sealed = ftll_commander::credentials::seal(&hub.sealer, &account, &value).unwrap();
            let capture = vault::Capture {
                machine: machine(index),
                origin: local.clone(),
                integration: integration.clone(),
                local_label: "Signed in".into(),
                info: value.check().unwrap(),
                sealed,
                scope: scope.clone(),
                label: None,
                replace: None,
                account,
            };
            match vault::capture(hub.core(), capture, now) {
                Ok((kept, version, _)) => {
                    hub.trace.push(format!("m{index} hands up {local} as {kept}"));
                    drop(hub);
                    match self.captured.get(&(index, local.clone())) {
                        Some(before) if *before != kept => {
                            self.violation(format!("{local} on m{index} was kept twice: {before} and {kept}"))
                        }
                        _ => {
                            self.captured.insert((index, local.clone()), kept.clone());
                        }
                    }
                    self.versions.entry(kept).or_insert(version);
                    self.satellites[index].handed.insert(local.clone());
                }
                Err(error) => hub.violations.push(format!("a capture failed: {error:?}")),
            }
        }
    }

    fn change(&mut self) {
        let Some(id) = self.some_account() else { return };
        let n = self.next();
        let change = match self.rng.below(4) {
            0 => vault::Change::Remove,
            1 => vault::Change::SetMachines(self.scope()),
            2 => vault::Change::Activate(Where::Everywhere),
            _ => vault::Change::Activate(Where::Machine {
                machine: machine(self.rng.below(MACHINES)),
            }),
        };
        let now = self.now();
        let mut hub = self.hub.lock().unwrap();
        hub.trace.push(format!("{change:?} {id}"));
        let done = vault::change(
            hub.core(),
            &RequestId(format!("change-{n}")),
            &id,
            change.clone(),
            &[],
            now,
        );
        drop(hub);
        if done.is_ok() && matches!(change, vault::Change::Remove) {
            self.removed.insert(id);
        }
    }

    /// The commander pushes to machine `index`; `loss` 0 is delivered and answered, 1 lost
    /// before the satellite got it, 2 applied there but the answer lost.
    fn push(&mut self, index: usize, loss: usize) {
        let mut hub = self.hub.lock().unwrap();
        if !hub.online[index] || hub.revoked[index] {
            return;
        }
        let plan = ftll_commander::credentials::push::plan(hub.core(), &machine(index)).unwrap();
        let mut accounts = Vec::new();
        for (row, active) in &plan.accounts {
            let value = ftll_commander::credentials::open(&hub.sealer, row).unwrap();
            accounts.push(credential::Wanted {
                id: row.id.clone(),
                integration: row.integration.clone(),
                label: row.label.clone(),
                kind: row.kind,
                version: row.version,
                value,
                active: *active,
            });
        }
        let hash = credential::push_hash(&accounts, &plan.endpoints, &plan.release);
        hub.trace.push(format!(
            "push to m{index}: {} accounts, release {:?}{}",
            accounts.len(),
            plan.release,
            ["", ", lost on the way", ", answer lost"][loss]
        ));
        drop(hub);
        if loss == 1 {
            return;
        }
        let push = Push::Apply {
            hash: hash.clone(),
            accounts,
            endpoints: plan.endpoints,
            release: plan.release,
        };
        let credentials = self.satellites[index].credentials.clone();
        let reply = self.runtime.block_on(async move { credentials.push(push).await });
        if loss == 2 {
            return;
        }
        match reply {
            Ok(Reply::Account(CReply::Applied {
                hash,
                results,
                released,
            })) => {
                let whole = !results
                    .iter()
                    .any(|r| matches!(r.applied, Applied::Failed { .. }));
                let now = self.now();
                let mut hub = self.hub.lock().unwrap();
                if let Err(error) = vault::record(
                    hub.core(),
                    &machine(index),
                    &hash,
                    &results,
                    &released,
                    whole,
                    now,
                ) {
                    hub.violations.push(format!("could not record: {error}"));
                }
            }
            other => self.violation(format!("m{index} answered a push with {other:?}")),
        }
    }

    fn scan(&mut self, index: usize) -> usize {
        let credentials = self.satellites[index].credentials.clone();
        self.runtime.block_on(async move { credentials.scan().await })
    }

    /// OpenCode on machine `index` refreshes one of its FTLL copies of a subscription login.
    fn refresh(&mut self, index: usize) -> Option<String> {
        let copies: Vec<(String, String)> = self.satellites[index]
            .opencode
            .credentials
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c.id.starts_with(credential::MANAGED) && c.value.expose().contains("\"oauth\""))
            .map(|c| (c.id.clone(), c.integration.clone()))
            .collect();
        if copies.is_empty() {
            return None;
        }
        let (local, _) = copies[self.rng.below(copies.len())].clone();
        let n = self.next();
        let refresh = format!("rt-sim-{}-r{n}", self.seed);
        self.values.push(refresh.clone());
        let json = serde_json::json!({"type": "oauth", "methodID": "device", "refresh": refresh, "access": format!("at-r{n}"), "expires": 10 + n});
        if let Some(c) = self.satellites[index]
            .opencode
            .credentials
            .lock()
            .unwrap()
            .iter_mut()
            .find(|c| c.id == local)
        {
            let next = json.to_string();
            self.hub
                .lock()
                .unwrap()
                .parents
                .insert(next.clone(), c.value.expose().to_owned());
            c.value = Value(Secret::new(next));
        }
        self.trace(format!("m{index}'s OpenCode refreshes {local}"));
        Some(local)
    }

    fn step(&mut self) {
        let index = self.rng.below(MACHINES);
        match self.rng.below(100) {
            0..12 => self.add_key(),
            12..20 => self.capture(index),
            20..30 => self.change(),
            30..55 => {
                let loss = match self.rng.below(10) {
                    0 => 1,
                    1 => 2,
                    _ => 0,
                };
                self.push(index, loss);
            }
            55..65 => {
                // Several machines refresh at once, then each sends its own up.
                let others: Vec<usize> = (0..MACHINES).filter(|_| self.rng.percent(50)).collect();
                for &machine in &others {
                    self.refresh(machine);
                }
                for machine in others {
                    if self.hub.lock().unwrap().online[machine] {
                        self.scan(machine);
                    }
                }
            }
            65..72 => {
                if self.hub.lock().unwrap().online[index] {
                    self.scan(index);
                }
            }
            72..78 => {
                // OpenCode says a login is broken there.
                let first = self.satellites[index]
                    .opencode
                    .credentials
                    .lock()
                    .unwrap()
                    .iter()
                    .find(|c| c.id.starts_with(credential::MANAGED))
                    .map(|c| c.id.clone());
                if let Some(local) = first {
                    self.trace(format!("m{index}'s OpenCode says {local} is broken"));
                    self.satellites[index]
                        .opencode
                        .broken
                        .lock()
                        .unwrap()
                        .insert(local, "refresh refused".into());
                }
            }
            78..86 => {
                let mut hub = self.hub.lock().unwrap();
                if hub.online[index] {
                    hub.online[index] = false;
                    hub.trace.push(format!("m{index}'s link drops"));
                } else {
                    drop(hub);
                    self.link(index);
                }
            }
            86..91 => {
                // The satellite restarts: OpenCode's store stays, its memory doesn't.
                self.trace(format!("m{index} restarts"));
                let opencode = self.satellites[index].opencode.clone();
                self.satellites[index].credentials = self.credentials_for(index, &opencode);
            }
            91..95 => {
                self.trace("the construct restarts".into());
                let mut hub = self.hub.lock().unwrap();
                hub.core = None;
                hub.core = Some(Core::open(self.dir.path()).unwrap());
                let was = hub.online;
                hub.online = [false; MACHINES];
                drop(hub);
                for (index, online) in was.iter().enumerate() {
                    if *online {
                        self.link(index);
                    }
                }
            }
            95..97 => {
                // Revoked: refused by its commander, the satellite forgets every account.
                let mut hub = self.hub.lock().unwrap();
                if hub.revoked.iter().any(|r| *r) || self.rng.percent(50) {
                    return;
                }
                hub.revoked[index] = true;
                hub.online[index] = false;
                hub.trace.push(format!("m{index} is revoked"));
                drop(hub);
                let credentials = self.satellites[index].credentials.clone();
                if let Err(error) = self
                    .runtime
                    .block_on(async move { credentials.forget_all().await })
                {
                    self.violation(format!("m{index} could not forget: {error}"));
                }
            }
            _ => {
                // Versions only go up.
                for (id, row) in self.rows() {
                    let seen = *self.versions.entry(id.clone()).or_insert(row.version);
                    if row.version < seen {
                        self.violation(format!("{id} went back from v{seen} to v{}", row.version));
                    }
                    self.versions.insert(id, row.version);
                }
            }
        }
    }

    /// Brings every machine left back, clears broken flags, and pushes and scans until nothing
    /// moves.
    fn settle(&mut self) {
        self.trace("settle".into());
        for index in 0..MACHINES {
            self.link(index);
            self.satellites[index].opencode.broken.lock().unwrap().clear();
        }
        for _ in 0..8 {
            let mut moved = 0;
            for index in 0..MACHINES {
                if self.hub.lock().unwrap().revoked[index] {
                    continue;
                }
                self.push(index, 0);
                moved += self.scan(index);
            }
            if moved == 0 {
                // One more round, so what the last scans sent reaches every machine.
                for index in 0..MACHINES {
                    self.push(index, 0);
                }
                return;
            }
        }
        self.violation("the accounts never settled".into());
    }

    fn check(&mut self) {
        let rows = self.rows();
        let mut hub = self.hub.lock().unwrap();
        let active = vault::actives(hub.core()).unwrap();
        let sealer = Sealer::from_bytes(&[7u8; 32]).unwrap();
        let revoked = hub.revoked;
        drop(hub);
        for (index, satellite) in self.satellites.iter().enumerate() {
            let stored = satellite.opencode.credentials.lock().unwrap().clone();
            let copies: Vec<&StoredCredential> = stored
                .iter()
                .filter(|c| c.id.starts_with(credential::MANAGED))
                .collect();
            if revoked[index] {
                if !copies.is_empty() {
                    self.violation(format!(
                        "revoked m{index} still holds {} FTLL copies",
                        copies.len()
                    ));
                }
                continue;
            }
            let mut held: BTreeMap<AccountId, Vec<&StoredCredential>> = BTreeMap::new();
            for copy in &copies {
                match AccountId::parse_local(&copy.id) {
                    Some((id, _)) => held.entry(id).or_default().push(copy),
                    None => self.violation(format!("m{index} holds a copy no account names: {}", copy.id)),
                }
            }
            for (id, row) in &rows {
                let wanted = row.scope.includes(&machine(index));
                match (wanted, held.get(id)) {
                    (true, Some(list)) if list.len() == 1 => {
                        let value = ftll_commander::credentials::open(&sealer, row).unwrap();
                        if list[0].value != value {
                            self.violation(format!(
                                "m{index}'s copy of {id} isn't the vault's v{}",
                                row.version
                            ));
                        }
                    }
                    (true, found) => self.violation(format!(
                        "m{index} should hold one copy of {id}, holds {}",
                        found.map_or(0, Vec::len)
                    )),
                    (false, Some(_)) => self.violation(format!("m{index} holds {id}, out of its scope")),
                    (false, None) => {}
                }
            }
            for id in held.keys() {
                if !rows.contains_key(id) {
                    self.violation(format!("m{index} still holds removed {id}"));
                }
            }
            // The copy agents use is the one the vault says, and at most one per provider.
            for integration in INTEGRATIONS {
                let actives = stored
                    .iter()
                    .filter(|c| c.integration == integration && c.active)
                    .count();
                if actives > 1 {
                    self.violation(format!("m{index} has {actives} active {integration} credentials"));
                }
                let chosen =
                    ftll_commander::credentials::active_on(&rows, &active, integration, &machine(index));
                if let Some(chosen) = chosen {
                    let on = held
                        .get(&chosen)
                        .and_then(|list| list.first())
                        .is_some_and(|c| c.active);
                    if !on {
                        self.violation(format!("m{index} doesn't use {chosen} for {integration}"));
                    }
                }
            }
            // Logins it handed up are gone from it.
            for local in &satellite.handed {
                if stored.iter().any(|c| &c.id == local) {
                    self.violation(format!("m{index} still holds {local}, which it handed up"));
                }
            }
        }
        // Every login handed up is in the vault unless it was removed.
        for ((index, local), id) in &self.captured {
            if !rows.contains_key(id) && !self.removed.contains(id) {
                self.violation(format!("the login {local} from m{index} was lost"));
            }
        }
        // No value in any byte of the commander's database.
        let mut bytes = Vec::new();
        for entry in std::fs::read_dir(self.dir.path()).unwrap().flatten() {
            if entry.path().is_file() {
                bytes.extend(std::fs::read(entry.path()).unwrap_or_default());
            }
        }
        let values =
            regex::bytes::RegexSet::new(self.values.iter().map(|value| regex::escape(value))).unwrap();
        for index in values.matches(&bytes).iter() {
            let value = &self.values[index];
            self.violation(format!("the construct's files hold the value {value}"));
        }
    }

    fn finish(mut self) -> Report {
        self.settle();
        self.check();
        let rows = self.rows();
        let hub = self.hub.lock().unwrap();
        let digest = {
            use std::hash::{Hash, Hasher};
            let mut state = std::collections::hash_map::DefaultHasher::new();
            hub.trace.hash(&mut state);
            for (id, row) in &rows {
                (id.as_str(), row.version, format!("{:?}", row.scope)).hash(&mut state);
            }
            state.finish()
        };
        Report {
            violations: hub.violations.clone(),
            trace: hub.trace.clone(),
            digest,
            accounts: rows.len() as u64,
            versions: rows.values().map(|row| row.version).sum(),
        }
    }
}

struct Report {
    violations: Vec<String>,
    trace: Vec<String>,
    digest: u64,
    accounts: u64,
    versions: u64,
}

fn random(seed: u64) -> Report {
    let mut sim = Sim::new(seed);
    for _ in 0..STEPS {
        sim.step();
    }
    sim.finish()
}

fn env(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

fn run_seed(seed: u64) -> Result<Report, String> {
    match std::panic::catch_unwind(|| random(seed)) {
        Ok(report) if report.violations.is_empty() => Ok(report),
        Ok(report) if env("FTLL_SIM_SEED") == Some(seed) => Err(format!(
            "{}\nhistory:\n  {}",
            report.violations.join("\n  "),
            report.trace.join("\n  ")
        )),
        Ok(report) => Err(report.violations.join("\n  ")),
        Err(panic) => Err(format!(
            "panicked: {}",
            panic
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| panic.downcast_ref::<&str>().copied())
                .unwrap_or("?")
        )),
    }
}

type Run = (BTreeMap<u64, u64>, [u64; 2], Vec<(u64, String)>);

fn run_all(first: u64, seeds: u64, threads: u64) -> Run {
    let totals = Mutex::new([0u64; 2]);
    let next = AtomicU64::new(first);
    let digests = Mutex::new(BTreeMap::new());
    let failures = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let seed = next.fetch_add(1, Ordering::Relaxed);
                    if seed >= first + seeds {
                        return;
                    }
                    match run_seed(seed) {
                        Ok(report) => {
                            digests.lock().unwrap().insert(seed, report.digest);
                            let mut totals = totals.lock().unwrap();
                            totals[0] += report.accounts;
                            totals[1] += report.versions;
                        }
                        Err(failure) => failures.lock().unwrap().push((seed, failure)),
                    }
                }
            });
        }
    });
    let mut failures = failures.into_inner().unwrap();
    failures.sort_by_key(|(seed, _)| *seed);
    (
        digests.into_inner().unwrap(),
        totals.into_inner().unwrap(),
        failures,
    )
}

#[test]
fn every_machine_converges_on_the_vault_and_no_value_is_ever_stored() {
    let started = Instant::now();
    if let Some(seed) = env("FTLL_SIM_SEED") {
        if let Err(failure) = run_seed(seed) {
            panic!("seed {seed}: {failure}");
        }
        return;
    }
    let seeds = env("FTLL_SIM_SEEDS").unwrap_or(ftll_testkit::tier::seeds(300));
    let first = env("FTLL_SIM_FIRST").unwrap_or(0);
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get() as u64);
    let threads = env("FTLL_SIM_THREADS").unwrap_or((cores / 3).max(1)).max(1);
    let (digests, [accounts, versions], failures) = run_all(first, seeds, threads);
    println!(
        "credentials simulation: {seeds} seeds from {first} on {threads} threads in {:.1}s, {} failed; \
         {accounts} accounts left, {versions} versions among them",
        started.elapsed().as_secs_f64(),
        failures.len()
    );
    if !failures.is_empty() {
        let shown: Vec<String> = failures
            .iter()
            .take(5)
            .map(|(seed, failure)| format!("seed {seed}: {failure}"))
            .collect();
        panic!(
            "{} of {seeds} seeds failed (rerun one with FTLL_SIM_SEED):\n{}",
            failures.len(),
            shown.join("\n")
        );
    }
    // The same seeds alone give the same histories as under load.
    let check = seeds.min(20);
    let (alone, _, _) = run_all(first, check, 1);
    let differing: Vec<u64> = alone
        .iter()
        .filter(|(seed, digest)| digests.get(seed) != Some(digest))
        .map(|(seed, _)| *seed)
        .collect();
    assert!(differing.is_empty(), "seeds {differing:?} are not deterministic");
}
