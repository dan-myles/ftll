//! The fleet as the Machines screen sees it: what the commander knows about each machine beside
//! its log (its load over the last hour, its backend's health), and the whole [`Fleet`] sent to a
//! `subscribe_fleet` client.
//!
//! Heartbeats move load every few seconds and never touch the log, so they live here in memory:
//! a commander that restarts starts its meters over. A fleet is a handful of machines, so each
//! change sends the client the whole snapshot again, and only when it differs from the last one
//! that client got.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::Duration;

use ftll_protocol::machine::{BackendHealth, Fleet, FleetMachine, HISTORY_LEN, HISTORY_STEP_SECS};
use ftll_protocol::{MachineId, Millis};
use tokio::sync::watch;

/// How often a fleet subscription looks again even when nothing said it changed: routes and
/// loadout drift move without telling anyone.
pub const RECHECK: Duration = Duration::from_secs(3);

/// What the commander remembers about machines between heartbeats.
#[derive(Debug)]
pub struct Live {
    seen: Mutex<HashMap<MachineId, Seen>>,
    changed: watch::Sender<u64>,
}

impl Default for Live {
    fn default() -> Self {
        Self {
            seen: Mutex::default(),
            changed: watch::channel(0).0,
        }
    }
}

#[derive(Debug, Default)]
struct Seen {
    /// `(step, most runs)`, oldest first, at most [`HISTORY_LEN`] steps.
    history: VecDeque<(u64, u32)>,
    backend: Option<BackendHealth>,
    // Build hosts and device mirrors (F1)
    /// What it last said it found it has.
    labels: Vec<ftll_protocol::fleet::Label>,
    // Baku (B1)
    /// The tools it installs itself, as it last said.
    tools: Vec<ftll_protocol::fleet::ToolState>,
}

fn step_of(now: Millis) -> u64 {
    u64::try_from(now).unwrap_or_default() / 1000 / HISTORY_STEP_SECS
}

impl Live {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<MachineId, Seen>> {
        self.seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Something a fleet subscriber shows changed.
    pub fn touch(&self) {
        self.changed.send_modify(|n| *n = n.wrapping_add(1));
    }

    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    /// A heartbeat or registration said `machine` has `runs` going at `now`.
    pub fn load(&self, machine: &MachineId, runs: u32, now: Millis) {
        {
            let mut seen = self.lock();
            let history = &mut seen.entry(machine.clone()).or_default().history;
            let step = step_of(now);
            match history.back_mut() {
                Some((last, most)) if *last == step => *most = (*most).max(runs),
                _ => history.push_back((step, runs)),
            }
            while history.len() > HISTORY_LEN {
                history.pop_front();
            }
        }
        self.touch();
    }

    pub fn backend(&self, machine: &MachineId, health: BackendHealth) {
        let changed = {
            let mut seen = self.lock();
            let slot = &mut seen.entry(machine.clone()).or_default().backend;
            let changed = slot.as_ref() != Some(&health);
            *slot = Some(health);
            changed
        };
        if changed {
            self.touch();
        }
    }

    // Build hosts and device mirrors (F1)
    /// `machine` detected `labels`, at registration or since.
    pub fn labels(&self, machine: &MachineId, mut labels: Vec<ftll_protocol::fleet::Label>) {
        labels.truncate(ftll_protocol::fleet::MAX_LABELS);
        for label in &mut labels {
            label.detected = true;
        }
        let changed = {
            let mut seen = self.lock();
            let slot = &mut seen.entry(machine.clone()).or_default().labels;
            let changed = *slot != labels;
            *slot = labels;
            changed
        };
        if changed {
            self.touch();
        }
    }

    // Baku (B1)
    /// `machine` said where the tools it installs itself stand.
    pub fn tools(&self, machine: &MachineId, tools: Vec<ftll_protocol::fleet::ToolState>) {
        let changed = {
            let mut seen = self.lock();
            let slot = &mut seen.entry(machine.clone()).or_default().tools;
            let changed = *slot != tools;
            *slot = tools;
            changed
        };
        if changed {
            self.touch();
        }
    }

    /// What `machine` offers by `values` (its roles and typed labels) beside what it detected.
    pub fn host(
        &self,
        machine: &MachineId,
        values: &ftll_protocol::settings::Values,
    ) -> ftll_protocol::fleet::Host {
        use ftll_protocol::fleet;
        let detected = self
            .lock()
            .get(machine)
            .map(|seen| seen.labels.clone())
            .unwrap_or_default();
        let typed = values
            .resolve(fleet::LABELS, Some(machine), None)
            .value
            .as_str()
            .and_then(|text| fleet::parse_labels(text).ok())
            .unwrap_or_default();
        let roles = fleet::roles(values, machine);
        let has = |key: &str| detected.iter().any(|l| l.key == key);
        let mut problems = Vec::new();
        // Only once the machine has said what it has: an empty list is "not heard yet".
        if roles.devices && !detected.is_empty() {
            if !has("xcode") && !has("android-sdk") {
                problems.push("Needs Xcode or the Android SDK to host devices".to_owned());
            }
            if !has("simlock") {
                problems.push("Simlock isn't installed".to_owned());
            }
        }
        // Baku (B1): roles first, then tools (F1 adds its own in the same order).
        let tools = self
            .lock()
            .get(machine)
            .map(|seen| seen.tools.clone())
            .unwrap_or_default();
        let capabilities = capabilities(&roles, &detected, &tools);
        fleet::Host {
            roles,
            labels: fleet::merge(&detected, &typed),
            problems,
            capabilities,
            ..fleet::Host::default()
        }
    }

    /// The last hour of `machine`'s load at `now`, one figure per step, oldest first: steps it
    /// sent nothing in read 0, and steps before it was first heard of are left out.
    pub fn history(&self, machine: &MachineId, now: Millis) -> Vec<u32> {
        let seen = self.lock();
        let Some(history) = seen.get(machine).map(|seen| &seen.history) else {
            return Vec::new();
        };
        let Some(&(first, _)) = history.front() else {
            return Vec::new();
        };
        let now = step_of(now);
        let from = first.max((now + 1).saturating_sub(HISTORY_LEN as u64));
        (from..=now)
            .map(|step| {
                history
                    .iter()
                    .find(|(at, _)| *at == step)
                    .map_or(0, |(_, most)| *most)
            })
            .collect()
    }

    // Boat machines (V1)
    /// `machine`'s backend health, as it last reported it.
    pub(crate) fn backend_of(&self, machine: &MachineId) -> Option<BackendHealth> {
        self.health(machine)
    }

    pub(crate) fn health(&self, machine: &MachineId) -> Option<BackendHealth> {
        self.lock().get(machine).and_then(|seen| seen.backend.clone())
    }

    /// Assembles the fleet from the registry's `machines` (routes filled), their loadout states
    /// and, for an admin, the devices.
    #[expect(
        clippy::too_many_arguments,
        reason = "the registry's parts the fleet joins: machines, configs and devices"
    )]
    pub fn fleet(
        &self,
        commander: String,
        home: Option<MachineId>,
        machines: Vec<ftll_protocol::machine::Machine>,
        mut config: Vec<ftll_protocol::config::MachineState>,
        devices: Vec<ftll_protocol::machine::Device>,
        admin: bool,
        now: Millis,
        // Build hosts and device mirrors (F1)
        values: &ftll_protocol::settings::Values,
    ) -> Fleet {
        let machines = machines
            .into_iter()
            .map(|machine| {
                let online = machine.status == ftll_protocol::machine::MachineStatus::Online;
                let config = config
                    .iter()
                    .position(|state| state.machine == machine.id)
                    .map(|at| config.swap_remove(at));
                FleetMachine {
                    history: self.history(&machine.id, now),
                    // A backend's health is only as good as the machine's last word: none offline.
                    backend: online.then(|| self.health(&machine.id)).flatten(),
                    config,
                    // Build hosts and device mirrors (F1)
                    host: Some(self.host(&machine.id, values)),
                    machine,
                }
            })
            .collect();
        Fleet {
            commander,
            home,
            you: None, // The subscription supplies the receiving app's device.
            machines,
            devices: if admin { devices } else { Vec::new() },
            admin,
            // SSH bootstrap (P2): filled by the fleet snapshot for an admin.
            ssh: Vec::new(),
            // Thread transfer (H9): filled by the subscription, from the commander's log.
            moves: Vec::new(),
            // Self-update (U6)
            software: Some(ftll_link::build::software().to_owned()),
            // Builds (F2): filled by the fleet snapshot, from the queue.
            activity: Default::default(),
            // Boat machines (V1): filled by the fleet snapshot for an admin.
            rent: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: Millis = HISTORY_STEP_SECS as Millis * 1000;

    #[test]
    fn load_history_keeps_each_steps_peak_and_reads_silent_steps_as_idle() {
        let live = Live::default();
        let studio: MachineId = "studio".into();
        let start = 1_000 * STEP;
        live.load(&studio, 1, start);
        live.load(&studio, 3, start + 10);
        live.load(&studio, 2, start + 20);
        // Nothing in the next step, then one run.
        live.load(&studio, 1, start + 2 * STEP);
        assert_eq!(live.history(&studio, start + 2 * STEP), vec![3, 0, 1]);
        // An hour later only the last hour is left.
        for step in 3..40 {
            live.load(&studio, 4, start + step * STEP);
        }
        let history = live.history(&studio, start + 39 * STEP);
        assert_eq!(history.len(), HISTORY_LEN);
        assert!(history.iter().all(|runs| *runs == 4), "{history:?}");
        assert!(live.history(&"other".into(), start).is_empty());
    }
}

// Baku (B1)
/// The 3D role and the Baku and Simlock tools on a machine with `roles`, that detected `labels`
/// and said `tools`. Nothing before the machine has said what it has.
fn capabilities(
    roles: &ftll_protocol::fleet::Roles,
    labels: &[ftll_protocol::fleet::Label],
    tools: &[ftll_protocol::fleet::ToolState],
) -> Vec<ftll_protocol::fleet::Capability> {
    use ftll_protocol::fleet::{CapState, Capability, Tool};
    if labels.is_empty() {
        return Vec::new();
    }
    let value = |key: &str| labels.iter().find(|l| l.key == key).and_then(|l| l.value.clone());
    let cap = |key: &str, state: CapState, reason: Option<&str>, version: Option<String>| Capability {
        key: key.to_owned(),
        state,
        reason: reason.map(str::to_owned),
        version,
    };
    // Fleet roles (F1): threads, builds and devices, and what a platform or toolchain rules out.
    let mac = value("os").as_deref() == Some("macos");
    let (xcode, android) = (
        value("xcode").is_some(),
        labels.iter().any(|l| l.key == "android-sdk"),
    );
    let switch = |key: &str, on: bool| {
        cap(
            key,
            if on { CapState::Available } else { CapState::Off },
            None,
            None,
        )
    };
    let threads = switch("threads", roles.threads && !roles.cordon);
    let builds = switch("builds", roles.build);
    let xcode_builds = match (mac, xcode) {
        (false, _) => cap(
            "xcode",
            CapState::Unavailable,
            Some("Xcode builds need macOS"),
            None,
        ),
        (true, false) => cap(
            "xcode",
            CapState::Unavailable,
            Some("Xcode builds need Xcode"),
            None,
        ),
        (true, true) => switch("xcode", roles.build),
    };
    let devices = if (mac && xcode) || android {
        switch("devices", roles.devices)
    } else {
        cap(
            "devices",
            CapState::Unavailable,
            Some("Devices need Xcode on macOS or the Android SDK"),
            None,
        )
    };
    let ios = match (mac, xcode) {
        (false, _) => cap(
            "ios",
            CapState::Unavailable,
            Some("iOS simulators need macOS with Xcode"),
            None,
        ),
        (true, false) => cap(
            "ios",
            CapState::Unavailable,
            Some("iOS simulators need Xcode"),
            None,
        ),
        (true, true) => switch("ios", roles.devices),
    };
    let android = if android {
        switch("android", roles.devices)
    } else {
        cap(
            "android",
            CapState::Unavailable,
            Some("Android emulators need the Android SDK"),
            None,
        )
    };
    let baku_platform = matches!(
        (value("os").as_deref(), value("arch").as_deref()),
        (Some("macos"), Some("arm64")) | (Some("linux"), Some("x86_64"))
    );
    let said = tools.iter().find(|t| t.tool == Tool::Baku);
    let baku = if !baku_platform {
        cap(
            "baku",
            CapState::Unavailable,
            Some("Baku needs macOS (Apple silicon) or Linux x86_64"),
            None,
        )
    } else if let Some(version) = value("baku") {
        cap("baku", CapState::Available, None, Some(version))
    } else if let Some(said) = said.filter(|t| t.state != CapState::Available) {
        cap("baku", said.state, said.reason.as_deref(), said.version.clone())
    } else if !roles.three_d {
        cap("baku", CapState::Off, None, None)
    } else {
        cap("baku", CapState::Unavailable, Some("Baku isn't installed"), None)
    };
    let three_d = if !baku_platform {
        cap(
            "3d",
            CapState::Unavailable,
            Some("3D needs macOS (Apple silicon) or Linux x86_64"),
            None,
        )
    } else if !roles.three_d {
        cap("3d", CapState::Off, None, None)
    } else {
        match baku.state {
            CapState::Available => cap("3d", CapState::Available, None, None),
            CapState::Installing => cap("3d", CapState::Unavailable, Some("Baku is installing"), None),
            _ => cap(
                "3d",
                CapState::Unavailable,
                Some(baku.reason.as_deref().unwrap_or("Baku isn't installed")),
                None,
            ),
        }
    };
    let simlock = match value("simlock") {
        Some(version) => cap("simlock", CapState::Available, None, Some(version)),
        None if !roles.devices => cap("simlock", CapState::Off, None, None),
        None => cap(
            "simlock",
            CapState::Unavailable,
            Some("Simlock isn't installed"),
            None,
        ),
    };
    vec![
        threads,
        builds,
        xcode_builds,
        devices,
        ios,
        android,
        three_d,
        baku,
        simlock,
    ]
}

#[cfg(test)]
mod capability_tests {
    use ftll_protocol::fleet::{CapState, Label, Roles, Tool, ToolState};

    fn labels(pairs: &[(&str, &str)]) -> Vec<Label> {
        pairs.iter().map(|(k, v)| Label::detected(k, Some(v))).collect()
    }

    /// One table of what a machine reads as, by platform, role, install and what it said.
    #[test]
    fn three_d_reads_from_the_platform_the_role_and_bakus_install() {
        let on = Roles {
            three_d: true,
            ..Roles::default()
        };
        let mac = labels(&[("os", "macos"), ("arch", "arm64")]);
        let state = |roles: &Roles, labels: &[Label], tools: &[ToolState]| {
            let caps = super::capabilities(roles, labels, tools);
            let of = |key: &str| {
                caps.iter()
                    .find(|c| c.key == key)
                    .expect("every machine has it")
                    .clone()
            };
            (of("3d").state, of("baku").state, of("3d").reason)
        };
        let mut installed = mac.clone();
        installed.push(Label::detected("baku", Some("0.6.1")));
        assert_eq!(
            state(&on, &installed, &[]),
            (CapState::Available, CapState::Available, None)
        );
        assert_eq!(state(&Roles::default(), &mac, &[]).0, CapState::Off);
        let installing = ToolState {
            tool: Tool::Baku,
            state: CapState::Installing,
            reason: None,
            version: None,
        };
        assert_eq!(
            state(&on, &mac, &[installing]),
            (
                CapState::Unavailable,
                CapState::Installing,
                Some("Baku is installing".into())
            )
        );
        let low = ToolState {
            tool: Tool::Baku,
            state: CapState::Unavailable,
            reason: Some("Not enough disk for Baku: 3.1 GB free, needs 5 GB".into()),
            version: None,
        };
        assert_eq!(
            state(&on, &mac, &[low]).2.as_deref(),
            Some("Not enough disk for Baku: 3.1 GB free, needs 5 GB")
        );
        let intel = labels(&[("os", "macos"), ("arch", "x86_64")]);
        assert_eq!(state(&on, &intel, &[]).0, CapState::Unavailable);
        assert!(
            super::capabilities(&on, &[], &[]).is_empty(),
            "nothing before the machine says"
        );
    }

    /// Fleet roles (F1): what each kind of machine can't do, and why, ahead of the tools. A Mac
    /// with Xcode hosts iOS; a Linux box never does, and hosts Android only with its SDK; a
    /// Boat-like Linux VM with no SDK can't host devices at all.
    #[test]
    fn roles_read_unavailable_with_a_reason_where_the_platform_rules_them_out() {
        let on = Roles {
            build: true,
            devices: true,
            ..Roles::default()
        };
        let read = |labels: &[Label]| -> Vec<(String, CapState, Option<String>)> {
            super::capabilities(&on, labels, &[])
                .into_iter()
                .map(|c| (c.key, c.state, c.reason))
                .collect()
        };
        let mac = read(&labels(&[("os", "macos"), ("arch", "arm64"), ("xcode", "16.4")]));
        let keys: Vec<&str> = mac.iter().map(|(k, ..)| k.as_str()).collect();
        assert_eq!(
            keys,
            [
                "threads", "builds", "xcode", "devices", "ios", "android", "3d", "baku", "simlock"
            ],
            "roles first, then tools"
        );
        let of = |caps: &[(String, CapState, Option<String>)], key: &str| {
            caps.iter()
                .find(|(k, ..)| k == key)
                .map(|(_, state, reason)| (*state, reason.clone()))
                .unwrap()
        };
        assert_eq!(of(&mac, "ios"), (CapState::Available, None));
        assert_eq!(
            of(&mac, "android"),
            (
                CapState::Unavailable,
                Some("Android emulators need the Android SDK".into())
            )
        );
        let linux = read(&labels(&[
            ("os", "linux"),
            ("arch", "x86_64"),
            ("android-sdk", "35"),
        ]));
        assert_eq!(
            of(&linux, "ios"),
            (
                CapState::Unavailable,
                Some("iOS simulators need macOS with Xcode".into())
            )
        );
        assert_eq!(
            of(&linux, "xcode"),
            (CapState::Unavailable, Some("Xcode builds need macOS".into()))
        );
        assert_eq!(of(&linux, "android"), (CapState::Available, None));
        let boat = read(&labels(&[("os", "linux"), ("arch", "x86_64")]));
        assert_eq!(
            of(&boat, "devices"),
            (
                CapState::Unavailable,
                Some("Devices need Xcode on macOS or the Android SDK".into())
            )
        );
        assert_eq!(of(&boat, "builds"), (CapState::Available, None));
        // A build machine runs no threads: off, which a switch can change, not unavailable.
        let build_machine = Roles { threads: false, ..on };
        let caps = super::capabilities(&build_machine, &labels(&[("os", "linux")]), &[]);
        assert_eq!(caps[0].state, CapState::Off);
    }
}
