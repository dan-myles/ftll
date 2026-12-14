//! Build hosts and device mirrors (unit F1, docs/FLEET.md): what each machine offers the fleet,
//! the builds agents run on build hosts, and the devices they lease on device hosts.
//!
//! - [`view`]: the Builds and Devices tabs of the Machines screen, and the roles block and
//!   switches on a machine's tile.
//! - [`mirror`]: a leased device's screen, in a thread's side panel and in the Devices tab.
//! - [`scenes`]: the states for snapshots.
//!
//! Each machine's roles and labels come with the fleet (`FleetMachine::host`); a switch on a
//! tile is a `settings.set` for that machine, shown once the commander's fleet says so.

pub mod mirror;
pub mod scenes;
pub mod view;

#[cfg(test)]
mod tests;

use std::collections::HashMap;

use ftll_protocol::fleet::{Activity, Build, Host, Lease};
use ftll_protocol::{MachineId, ThreadId};
use serde_json::Value;

use crate::app::State;

/// The Machines screen's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Tab {
    #[default]
    Machines,
    Builds,
    Devices,
}

impl Tab {
    pub const ALL: [Tab; 3] = [Tab::Machines, Tab::Builds, Tab::Devices];

    pub fn name(self) -> &'static str {
        match self {
            Tab::Machines => "Machines",
            Tab::Builds => "Builds",
            Tab::Devices => "Devices",
        }
    }
}

/// What the app knows about builds and leases, and how the Machines screen shows them.
#[derive(Debug, Clone, Default)]
pub struct Fleet {
    pub activity: Activity,
    pub tab: Tab,
    /// The picture each lease's mirror shows, by lease id.
    pub pictures: HashMap<String, mirror::Picture>,
    /// The last lines of each running build's log, by build id.
    pub logs: HashMap<String, Vec<String>>,
    /// The lease whose mirror fills the Devices tab.
    pub focus: Option<String>,
}

impl Fleet {
    /// The lease `thread` holds, if any.
    pub fn lease_of(&self, thread: &ThreadId) -> Option<&Lease> {
        self.activity.leases.iter().find(|l| &l.thread == thread)
    }

    /// `thread`'s builds, newest first.
    pub fn builds_of<'a>(&'a self, thread: &'a ThreadId) -> impl Iterator<Item = &'a Build> + 'a {
        self.activity
            .builds
            .iter()
            .rev()
            .filter(move |b| &b.thread == thread)
    }
}

/// Each machine that offers anything, with what it offers.
pub fn hosts(s: &State) -> Vec<(&MachineId, &Host)> {
    crate::machines::fleet(s)
        .map(|f| {
            f.machines
                .iter()
                .filter_map(|m| Some((&m.machine.id, m.host.as_ref()?)))
                .collect()
        })
        .unwrap_or_default()
}

/// What `machine` offers, when the commander said.
pub fn host<'a>(s: &'a State, machine: &MachineId) -> Option<&'a Host> {
    crate::machines::fleet(s)?.machine(machine)?.host.as_ref()
}

/// Whether any machine offers builds or devices: the tabs show only then.
pub fn any_role(s: &State) -> bool {
    hosts(s).iter().any(|(_, h)| h.roles.build || h.roles.devices)
}

impl State {
    pub fn fleet_tab(&mut self, tab: Tab) {
        self.fleet.tab = tab;
        self.fleet.focus = None;
    }

    /// The lease the open thread holds.
    pub fn thread_lease(&self) -> Option<&Lease> {
        self.fleet.lease_of(self.selected.as_ref()?)
    }

    /// Turns a role on or off for `machine`: `ftll_protocol::fleet::BUILD` or `DEVICES`.
    pub fn set_role(&mut self, machine: MachineId, key: &'static str, on: bool) {
        self.set_machine_setting(machine, key, Value::Bool(on));
    }

    /// Fills the Devices tab with `lease`'s mirror, or goes back to the cards.
    pub fn focus_device(&mut self, lease: Option<String>) {
        self.fleet.focus = lease;
    }
}
