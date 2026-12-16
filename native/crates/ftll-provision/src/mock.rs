//! A provider in memory, deterministic, with the faults a real one has: a slow start, a create
//! whose answer is lost after the VM exists, 5xx, 429, a VM that never becomes ready, and a VM
//! deleted behind FTLL's back. It honours idempotency keys as Boat does (same key and body, same
//! VM; same key and another body, a conflict).
//!
//! Its clock is the number of times a VM was read: a VM made with [`Faults::slow_ready`] `= n`
//! reads as starting `n` times, then running. No wall-clock time is involved.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use crate::provider::{
    BoxFuture, Exec, ExecOutcome, KeyInfo, MachineProvider, ProviderError, Result, Spec, Vm, VmState,
};

/// Faults to inject. Each one-shot fault is used up by the call it hits.
#[derive(Debug, Default, Clone)]
pub struct Faults {
    /// Reads of a new or resumed VM that still say "starting".
    pub slow_ready: u32,
    /// The next create makes the VM, then answers as if the connection dropped.
    pub lose_create_answer: bool,
    /// The next N calls of any kind fail with a 5xx.
    pub server_errors: u32,
    /// The next N calls of any kind fail with a 429.
    pub rate_limits: u32,
    /// New VMs never leave "starting".
    pub never_ready: bool,
    /// The key is refused.
    pub unauthorized: bool,
}

/// One call the provider saw, for tests to assert on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    Validate,
    Create { idempotency_key: String },
    Get(String),
    List,
    Stop(String),
    Resume(String),
    Delete(String),
    Extend(String, u64),
    Exec { id: String, command: String },
}

/// Runs the bootstrap a test hands to `exec`. The default answers success without running it.
pub type ExecHook = Arc<dyn Fn(&str, &Exec) -> ExecOutcome + Send + Sync>;

struct MockVm {
    vm: Vm,
    reads_left: u32,
    never_ready: bool,
    spec: Spec,
}

#[derive(Default)]
struct State {
    vms: BTreeMap<String, MockVm>,
    /// Idempotency key → (the spec it was used with, the VM it made).
    keys: BTreeMap<String, (Spec, String)>,
    next: u32,
    faults: Faults,
    calls: Vec<Call>,
    /// Every stdin an exec received, so leak tests can search them.
    stdins: VecDeque<String>,
}

#[derive(Clone, Default)]
pub struct MockProvider {
    state: Arc<Mutex<State>>,
    exec_hook: Option<ExecHook>,
}

impl MockProvider {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_exec(mut self, hook: ExecHook) -> Self {
        self.exec_hook = Some(hook);
        self
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_faults(&self, faults: Faults) {
        self.lock().faults = faults;
    }

    pub fn faults(&self) -> Faults {
        self.lock().faults.clone()
    }

    pub fn calls(&self) -> Vec<Call> {
        self.lock().calls.clone()
    }

    pub fn stdins(&self) -> Vec<String> {
        self.lock().stdins.iter().cloned().collect()
    }

    /// Every VM, in any state, whoever owns it.
    pub fn vms(&self) -> Vec<Vm> {
        self.lock().vms.values().map(|vm| vm.vm.clone()).collect()
    }

    pub fn creates(&self) -> usize {
        self.lock().keys.len()
    }

    /// Puts a VM there that FTLL didn't make (another commander's, or untagged).
    pub fn insert_foreign(&self, labels: BTreeMap<String, String>, state: VmState) -> String {
        let mut st = self.lock();
        st.next += 1;
        let id = mock_id(st.next);
        let vm = Vm {
            id: id.clone(),
            state,
            status: format!("{state:?}").to_lowercase(),
            labels: labels.clone(),
            size: None,
            stops_at: None,
            cost_micro_dollars: None,
            reason: None,
        };
        let spec = Spec {
            satellite: None,
            size: crate::provider::Size::Small,
            ttl_secs: 3600,
            name: "foreign".into(),
            labels,
        };
        st.vms.insert(
            id.clone(),
            MockVm {
                vm,
                reads_left: 0,
                never_ready: false,
                spec,
            },
        );
        id
    }

    /// Deletes a VM as if someone did it in the provider's dashboard.
    pub fn delete_outside(&self, id: &str) {
        self.lock().vms.remove(id);
    }

    /// Stops a VM as its auto-stop would.
    pub fn auto_stop(&self, id: &str) {
        if let Some(vm) = self.lock().vms.get_mut(id) {
            vm.vm.state = VmState::Stopped;
            vm.vm.status = "archived".into();
        }
    }

    fn enter(&self, call: Call) -> Result<std::sync::MutexGuard<'_, State>> {
        let mut st = self.lock();
        st.calls.push(call);
        if st.faults.unauthorized {
            return Err(ProviderError::Unauthorized("401 unauthorized".into()));
        }
        if st.faults.server_errors > 0 {
            st.faults.server_errors -= 1;
            return Err(ProviderError::Transient("500 http_500".into()));
        }
        if st.faults.rate_limits > 0 {
            st.faults.rate_limits -= 1;
            return Err(ProviderError::RateLimited {
                code: "rate_limited".into(),
                retry_after: std::time::Duration::from_secs(1),
            });
        }
        Ok(st)
    }
}

fn mock_id(n: u32) -> String {
    // Boat's alphabet, so ids pass the same checks.
    const ALPHABET: &[u8] = b"23456789abcdefghjkmnpqrstuvwxyz";
    let mut out = String::from("bx_");
    let mut n = n as usize;
    for _ in 0..8 {
        out.push(ALPHABET[n % ALPHABET.len()] as char);
        n /= ALPHABET.len();
    }
    out
}

fn read(vm: &mut MockVm) -> Vm {
    if vm.vm.state == VmState::Starting && !vm.never_ready {
        if vm.reads_left == 0 {
            vm.vm.state = VmState::Running;
            vm.vm.status = "ready".into();
        } else {
            vm.reads_left -= 1;
        }
    }
    if vm.vm.state == VmState::Stopping {
        vm.vm.state = VmState::Stopped;
        vm.vm.status = "archived".into();
    }
    vm.vm.clone()
}

impl MachineProvider for MockProvider {
    fn name(&self) -> &'static str {
        "boat"
    }

    fn validate(&self) -> BoxFuture<'_, Result<KeyInfo>> {
        Box::pin(async move {
            drop(self.enter(Call::Validate)?);
            Ok(KeyInfo {
                account: Some("mock".into()),
                scope: None,
            })
        })
    }

    fn create<'a>(&'a self, spec: &'a Spec, idempotency_key: &'a str) -> BoxFuture<'a, Result<Vm>> {
        Box::pin(async move {
            let mut st = self.enter(Call::Create {
                idempotency_key: idempotency_key.to_owned(),
            })?;
            if let Some((first, id)) = st.keys.get(idempotency_key).cloned() {
                if first != *spec {
                    return Err(ProviderError::Conflict {
                        code: "idempotency_key_reused".into(),
                        message: "same key, another body".into(),
                    });
                }
                let vm = st.vms.get_mut(&id).map(|vm| vm.vm.clone());
                return vm.ok_or(ProviderError::NotFound);
            }
            st.next += 1;
            let id = mock_id(st.next);
            let vm = Vm {
                id: id.clone(),
                state: VmState::Starting,
                status: "provisioning".into(),
                labels: spec.labels.clone(),
                size: Some(spec.size),
                stops_at: None,
                cost_micro_dollars: Some(0),
                reason: None,
            };
            let slow = st.faults.slow_ready;
            let never = st.faults.never_ready;
            st.vms.insert(
                id.clone(),
                MockVm {
                    vm: vm.clone(),
                    reads_left: slow,
                    never_ready: never,
                    spec: spec.clone(),
                },
            );
            st.keys.insert(idempotency_key.to_owned(), (spec.clone(), id));
            if st.faults.lose_create_answer {
                st.faults.lose_create_answer = false;
                return Err(ProviderError::Transient("the connection dropped".into()));
            }
            Ok(vm)
        })
    }

    fn get<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<Vm>> {
        Box::pin(async move {
            let mut st = self.enter(Call::Get(id.to_owned()))?;
            st.vms.get_mut(id).map(read).ok_or(ProviderError::NotFound)
        })
    }

    fn list_owned<'a>(&'a self, commander: &'a str) -> BoxFuture<'a, Result<Vec<Vm>>> {
        Box::pin(async move {
            let mut st = self.enter(Call::List)?;
            Ok(st
                .vms
                .values_mut()
                .filter(|vm| vm.vm.owned_by(commander))
                .map(|vm| vm.vm.clone())
                .collect())
        })
    }

    fn stop<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let mut st = self.enter(Call::Stop(id.to_owned()))?;
            let vm = st.vms.get_mut(id).ok_or(ProviderError::NotFound)?;
            if matches!(vm.vm.state, VmState::Running | VmState::Starting) {
                vm.vm.state = VmState::Stopping;
                vm.vm.status = "archiving".into();
            }
            Ok(())
        })
    }

    fn resume<'a>(&'a self, id: &'a str, _ttl_secs: u64) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let mut st = self.enter(Call::Resume(id.to_owned()))?;
            let slow = st.faults.slow_ready;
            let vm = st.vms.get_mut(id).ok_or(ProviderError::NotFound)?;
            if matches!(vm.vm.state, VmState::Stopped | VmState::Errored) {
                vm.vm.state = VmState::Starting;
                vm.vm.status = "provisioning".into();
                vm.reads_left = slow;
            }
            Ok(())
        })
    }

    fn delete<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let mut st = self.enter(Call::Delete(id.to_owned()))?;
            st.vms.remove(id).map(drop).ok_or(ProviderError::NotFound)
        })
    }

    fn extend<'a>(&'a self, id: &'a str, ttl_secs: u64) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let st = self.enter(Call::Extend(id.to_owned(), ttl_secs))?;
            st.vms.get(id).map(drop).ok_or(ProviderError::NotFound)
        })
    }

    fn exec<'a>(&'a self, id: &'a str, exec: Exec) -> BoxFuture<'a, Result<ExecOutcome>> {
        Box::pin(async move {
            {
                let mut st = self.enter(Call::Exec {
                    id: id.to_owned(),
                    command: exec.command.clone(),
                })?;
                let vm = st.vms.get(id).ok_or(ProviderError::NotFound)?;
                if vm.vm.state != VmState::Running {
                    return Err(ProviderError::Conflict {
                        code: "sandbox_not_ready".into(),
                        message: "not running".into(),
                    });
                }
                let _ = &vm.spec;
                st.stdins.push_back(exec.stdin.to_string());
            }
            match &self.exec_hook {
                Some(hook) => {
                    let hook = hook.clone();
                    let id = id.to_owned();
                    tokio::task::spawn_blocking(move || hook(&id, &exec))
                        .await
                        .map_err(|e| ProviderError::Transient(e.to_string()))
                }
                None => Ok(ExecOutcome {
                    exit_code: 0,
                    output: String::new(),
                }),
            }
        })
    }
}
