//! Brings the ledger in line with the provider, on every commander start and on a timer.
//!
//! - An intent with no provider id: a VM labelled with its intent is **adopted**; with none, the
//!   intent is handed back to be created again with the **same idempotency key**.
//! - An intent whose VM is gone: marked **deleted**.
//! - An intent whose VM is there: its provider state is **observed** (and its run time counted).
//! - A VM labelled with this commander but no intent FTLL knows: **reported**, never touched.
//! - A VM without this commander's label (untagged, or another commander's) is never read into
//!   the ledger and never acted on: the list asks only for this commander's label, and each VM's
//!   labels are checked again here.

use crate::drive::{DriveError, Driver};
use crate::ledger::{Op, ProviderState};
use crate::provider::{ProviderError, Vm};

/// What a reconcile found and did.
#[derive(Debug, Default, Clone)]
pub struct Report {
    /// Intents whose VM was found by its label and recorded.
    pub adopted: Vec<String>,
    /// Intents with work left (a create to send again, a setup to finish): run them.
    pub resume: Vec<String>,
    /// Intents whose VM is gone.
    pub deleted: Vec<String>,
    /// This commander's VMs that no intent knows. Left alone.
    pub orphans: Vec<Vm>,
}

impl Driver {
    pub async fn reconcile(&self) -> Result<Report, DriveError> {
        let mut report = Report::default();
        let owned: Vec<Vm> = self
            .provider
            .list_owned(&self.commander)
            .await?
            .into_iter()
            .filter(|vm| vm.owned_by(&self.commander))
            .collect();
        let intents = self.ledger.lock().unwrap_or_else(|e| e.into_inner()).live()?;

        for intent in &intents {
            if intent.op == Some(Op::Cancel) {
                if self.idle(&intent.id) {
                    report.resume.push(intent.id.clone());
                }
                continue;
            }
            match &intent.provider_id {
                None => {
                    if let Some(vm) = owned.iter().find(|vm| vm.intent() == Some(intent.id.as_str())) {
                        let now = (self.clock)();
                        let mut ledger = self.ledger.lock().unwrap_or_else(|e| e.into_inner());
                        ledger.set_provider_id(&intent.id, &vm.id, now)?;
                        ledger.observe(&intent.id, vm, now)?;
                        report.adopted.push(intent.id.clone());
                    }
                    if intent.op.is_some() && self.idle(&intent.id) {
                        report.resume.push(intent.id.clone());
                    }
                }
                Some(provider_id) => {
                    let listed = owned.iter().find(|vm| &vm.id == provider_id);
                    let vm = match listed {
                        Some(vm) => Some(vm.clone()),
                        // Not listed: confirm with a direct read before calling it gone.
                        None => match self.provider.get(provider_id).await {
                            Ok(vm) if vm.owned_by(&self.commander) => Some(vm),
                            Ok(_) | Err(ProviderError::NotFound) => None,
                            Err(error) => return Err(error.into()),
                        },
                    };
                    let now = (self.clock)();
                    let mut ledger = self.ledger.lock().unwrap_or_else(|e| e.into_inner());
                    match vm {
                        Some(vm) => {
                            let seen = ledger.observe(&intent.id, &vm, now)?;
                            match seen.op {
                                Some(Op::Create | Op::Bootstrap | Op::Cancel)
                                    if seen.provider_state != ProviderState::Deleted
                                        && self.idle(&intent.id) =>
                                {
                                    report.resume.push(intent.id.clone());
                                }
                                // A stop, resume, drain or delete whose flow died with the
                                // commander: the provider state above is the truth; the user acts
                                // again if they still want it.
                                Some(_) if self.idle(&intent.id) => ledger.set_op(&intent.id, None, now)?,
                                _ => {}
                            }
                        }
                        None => {
                            ledger.mark_deleted(&intent.id, now)?;
                            report.deleted.push(intent.id.clone());
                        }
                    }
                }
            }
        }

        let known: std::collections::HashSet<&str> = intents
            .iter()
            .flat_map(|intent| [Some(intent.id.as_str()), intent.provider_id.as_deref()])
            .flatten()
            .collect();
        let ledger = self.ledger.lock().unwrap_or_else(|e| e.into_inner());
        for vm in owned {
            let by_intent = vm.intent().is_some_and(|id| known.contains(id));
            let by_id = known.contains(vm.id.as_str()) || ledger.by_provider_id(&vm.id)?.is_some();
            if !by_intent && !by_id {
                tracing::info!(
                    vm = vm.id,
                    "a VM labelled for this construct has no intent; leaving it"
                );
                report.orphans.push(vm);
            }
        }
        Ok(report)
    }
}
