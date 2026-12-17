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

// The fleet map (V2)
pub(crate) mod inspector;
pub mod keyboard;
pub mod map;
pub mod mirror;
pub mod scenes;
pub mod view;
pub mod watch;

#[cfg(test)]
mod tests;

use std::collections::HashMap;

use ftll_client::Update;
use ftll_protocol::fleet::{Activity, Build, Host, Lease, Tool};
use ftll_protocol::{MachineId, RequestId, ThreadId};
use serde_json::Value;

use crate::app::State;

// Builds (F2)
/// Log lines a build's open log keeps.
pub const LOG_LINES: usize = 400;

/// Fleet durations share a single wake. The Machines pages only show whole minutes.
pub fn poll_clock(s: &mut State, now: f64, tx: &mut rune::Tx) -> bool {
    const TICK: rune::WakeKey = rune::WakeKey::new(u64::from_be_bytes(*b"fleetAge"));
    let period = if s.outbox.is_none() || s.sidebar.clock.is_some() || !tx.window_visible() {
        None
    } else if inspector::shows_time(s)
        || (s.thread_lease().is_some() && crate::home::conversation_visible(s) && s.git.overview.is_none())
    {
        Some(1.)
    } else if crate::machines::shows_minutes(s) {
        Some(60.)
    } else {
        None
    };
    let Some(period) = period else {
        if s.fleet.clock_tick.take().is_some() {
            tx.cancel_wake(TICK);
        }
        return false;
    };
    let due = s.fleet.clock_tick.get_or_insert(now + period);
    *due = due.min(now + period);
    let tick = now >= *due;
    if tick {
        *due = now + period;
    }
    tx.wake_at_key(TICK, *due);
    tick
}

/// The Machines screen's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Tab {
    // The fleet map (V2): the first tab, and the one the screen opens on.
    #[default]
    Map,
    Machines,
    Builds,
    Devices,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::Map, Tab::Machines, Tab::Builds, Tab::Devices];

    pub fn name(self) -> &'static str {
        match self {
            Tab::Map => "Map",
            Tab::Machines => "Machines",
            Tab::Builds => "Builds",
            Tab::Devices => "Devices",
        }
    }
}

/// What the app knows about builds and leases, and how the Machines screen shows them.
#[derive(Default)]
pub struct Fleet {
    pub activity: Activity,
    pub tab: Tab,
    // The fleet map (V2)
    pub map: map::Map,
    /// The picture each lease's mirror shows, by lease id.
    pub pictures: HashMap<String, mirror::Picture>,
    /// The last lines of each running build's log, by build id.
    pub logs: HashMap<String, Vec<String>>,
    /// The lease whose mirror fills the Devices tab.
    pub focus: Option<String>,
    // Builds (F2)
    /// The build whose log is open in the Builds tab.
    pub open_log: Option<String>,
    pub build_host: Option<MachineId>,
    pub host_menu: bool,
    page: Option<LogPage>,
    page_request: Option<(RequestId, u64)>,
    /// How far each open log has been read, in bytes.
    pub read: HashMap<String, u64>,
    /// The log read in flight, by request: the build it reads.
    pub reading: Option<(RequestId, String)>,
    /// A cancel or read that failed, in words.
    pub error: Option<String>,
    /// Mirrors on screen, by lease ([`watch`]).
    pub watches: HashMap<String, watch::Watch>,
    /// Wakes the window when a mirror has a new picture.
    pub waker: Option<rune::Waker>,
    clock_tick: Option<f64>,
    /// Worker tool installations and their results, by machine.
    pub setup: Setup,
}

struct LogPage {
    base: u64,
    from: u64,
    next: u64,
    len: u64,
    text: String,
}

/// Setting Simlock up on device hosts, from their tiles.
#[derive(Debug, Clone, Default)]
pub struct Setup {
    /// Requests in flight, by the machine and tool they set up.
    pub asked: HashMap<ftll_protocol::RequestId, (MachineId, Tool)>,
    /// What the last setup of each tool on each machine said: its steps, or why it failed.
    pub said: HashMap<(MachineId, Tool), Result<Vec<String>, String>>,
}

impl Setup {
    pub fn running(&self, machine: &MachineId, tool: Tool) -> bool {
        self.asked.values().any(|(m, t)| m == machine && *t == tool)
    }
}

impl Fleet {
    /// `thread`'s builds, newest first.
    pub fn builds_of<'a>(&'a self, thread: &'a ThreadId) -> impl Iterator<Item = &'a Build> + 'a {
        self.activity
            .builds
            .iter()
            .rev()
            .filter(move |b| &b.thread == thread)
    }
}

// Builds (F2)
/// Builds across the fleet as the commander last said, newest first.
pub fn builds(s: &State) -> &[Build] {
    crate::machines::fleet(s)
        .map(|f| f.activity.builds.as_slice())
        .unwrap_or_default()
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

// Fleet roles (F1)
/// Where `thread`'s build or device is, and why, as the agent's result says it:
/// "forge, the build machine", "laptop, this thread's own machine: no other build machine could take it".
pub fn ran_on(
    s: &State,
    thread: &ftll_protocol::ThreadId,
    machine: &MachineId,
    work: ftll_protocol::fleet::Work,
) -> String {
    let found = crate::machines::fleet(s).and_then(|f| f.machine(machine));
    let name = found.map_or_else(|| machine.to_string(), |m| m.machine.name.clone());
    let roles = found
        .and_then(|m| m.host.as_ref())
        .map(|h| h.roles)
        .unwrap_or_default();
    let own = s
        .store
        .shell
        .threads
        .iter()
        .find(|t| &t.id == thread)
        .and_then(|t| t.machine.as_ref())
        == Some(machine);
    ftll_protocol::fleet::ran_on(&name, &roles, own, work)
}

/// Every device leased now, as the commander's fleet says.
pub fn leases(s: &State) -> &[Lease] {
    crate::machines::fleet(s).map_or(&[], |f| f.activity.leases.as_slice())
}

/// Whether any machine offers builds or devices: the tabs show only then.
pub fn any_role(s: &State) -> bool {
    hosts(s).iter().any(|(_, h)| h.roles.build || h.roles.devices)
}

impl State {
    pub fn fleet_tab(&mut self, tab: Tab) {
        // The fleet map (V2): it opens fitted, on the whole fleet.
        if tab == Tab::Map && self.fleet.tab != Tab::Map {
            self.fleet.map.zoom = 1.0;
            self.fleet.map.pan = [0.0, 0.0];
        }
        self.fleet.tab = tab;
        self.fleet.host_menu = false;
        if tab == Tab::Builds {
            self.select_build(false);
        }
        self.fleet.focus = None;
    }

    // Builds (F2)
    /// Whether the open thread has builds the fleet knows of.
    pub fn thread_has_builds(&self) -> bool {
        self.selected
            .as_ref()
            .is_some_and(|thread| builds(self).iter().any(|b| &b.thread == thread))
    }

    /// The lease the open thread holds.
    pub fn thread_lease(&self) -> Option<&Lease> {
        let thread = self.selected.as_ref()?;
        leases(self).iter().find(|l| &l.thread == thread)
    }

    /// Gives `lease` back now. The fleet shows it gone once the commander released it.
    pub fn release_device(&mut self, lease: String) {
        if self.focused_device() == Some(lease.as_str()) {
            self.fleet.focus = None;
        }
        if self
            .send(ftll_protocol::Command::Fleet(
                ftll_protocol::fleet::Command::Release { lease },
            ))
            .is_none()
        {
            self.machines.error = self.notice.take();
        }
    }

    /// Sets `tool` (Simlock, or Baku for B1) up on `machine`, as its tile's confirmation said.
    pub fn setup_tool(&mut self, machine: MachineId, tool: Tool) {
        if self.fleet.setup.running(&machine, tool) {
            return;
        }
        let command = ftll_protocol::Command::Fleet(ftll_protocol::fleet::Command::Setup {
            machine: machine.clone(),
            tool,
        });
        match self.send(command) {
            Some(id) => {
                self.fleet.setup.said.remove(&(machine.clone(), tool));
                self.fleet.setup.asked.insert(id, (machine, tool));
            }
            None => self.machines.error = self.notice.take(),
        }
    }

    pub(crate) fn setup_update(&mut self, update: &ftll_client::Update) {
        use ftll_client::Update;
        let (request, outcome) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error)),
            _ => return,
        };
        let Some(what) = self.fleet.setup.asked.remove(request) else {
            return;
        };
        let said = match outcome {
            Ok(ftll_protocol::Reply::Fleet(ftll_protocol::fleet::Reply::SetUp { steps })) => {
                Ok(steps.clone())
            }
            Ok(other) => Err(format!("{other:?}")),
            Err(error) => Err(error.message.clone()),
        };
        self.fleet.setup.said.insert(what, said);
    }

    fn focused_device(&self) -> Option<&str> {
        self.fleet.focus.as_deref()
    }

    /// Turns a role on or off for `machine`: `ftll_protocol::fleet::THREADS`, `BUILD` or `DEVICES`.
    pub fn set_role(&mut self, machine: MachineId, key: &'static str, on: bool) {
        self.set_machine_setting(machine, key, Value::Bool(on));
    }

    // Builds (F2)
    /// Stops build `id`, or takes it off the queue.
    pub fn cancel_build(&mut self, id: String) {
        let command = ftll_protocol::Command::Build(ftll_protocol::build::Command::Cancel { build: id });
        if self.send(command).is_none() {
            self.fleet.error = self.notice.take();
        }
    }

    fn log_page(&mut self, after: u64) {
        let Some(build) = self.fleet.open_log.clone() else {
            return;
        };
        self.fleet.error = None;
        self.fleet.page_request = self
            .send(ftll_protocol::Command::Build(
                ftll_protocol::build::Command::Logs { build, after },
            ))
            .map(|request| (request, after));
        if self.fleet.page_request.is_none() {
            self.fleet.error = self.notice.take();
        }
    }

    pub fn toggle_build_log(&mut self, id: String) {
        self.fleet.page = None;
        self.fleet.page_request = None;
        self.fleet.reading = None;
        self.fleet.error = None;
        if self.fleet.open_log.as_ref() == Some(&id) {
            self.fleet.open_log = None;
            return;
        }
        self.fleet.open_log = Some(id);
        self.read_build_log(None);
    }

    fn read_build_log(&mut self, known: Option<u64>) {
        let Some(id) = self.fleet.open_log.clone() else {
            return;
        };
        if self.fleet.reading.is_some() {
            return;
        }
        let after = self.fleet.read.get(&id).copied().unwrap_or(0);
        let len = builds(self)
            .iter()
            .find(|b| b.id == id)
            .map_or(0, |b| b.log_len)
            .max(known.unwrap_or(0));
        if after > 0 && after >= len {
            return;
        }
        let command = ftll_protocol::Command::Build(ftll_protocol::build::Command::Logs {
            build: id.clone(),
            after,
        });
        match self.send(command) {
            Some(request) => self.fleet.reading = Some((request, id)),
            None => self.fleet.error = self.notice.take(),
        }
    }

    pub(crate) fn fleet_update(&mut self, update: &Update) {
        use ftll_protocol::build::Reply as BuildReply;
        use ftll_protocol::{Reply, StreamItem};
        match update {
            // A build's log grew, or a build ended: read on.
            Update::Stream {
                item: StreamItem::Fleet(fleet),
                ..
            } => {
                self.fleet.map.fleet_changed();
                if self.git.open
                    && self.git.tab == crate::git::Tab::Device
                    && let Some(held) = self.thread_lease()
                    && !fleet
                        .activity
                        .leases
                        .iter()
                        .any(|lease| lease.thread == held.thread)
                {
                    self.git.open = false;
                }
                if self
                    .fleet
                    .focus
                    .as_ref()
                    .is_some_and(|id| !fleet.activity.leases.iter().any(|l| &l.id == id))
                {
                    self.fleet.focus = None;
                }
                if let Some(open) = self.fleet.open_log.as_deref()
                    && let Some(build) = fleet.activity.builds.iter().find(|b| b.id == open)
                    && build.log_len > 0
                {
                    self.read_build_log(Some(build.log_len));
                }
            }
            Update::Replied {
                request,
                reply:
                    Reply::Build(BuildReply::Log {
                        build,
                        text,
                        from,
                        next,
                        len,
                    }),
            } if self.fleet.open_log.as_ref() == Some(build) => {
                if let Some((pending, after)) = &self.fleet.page_request
                    && pending == request
                {
                    // If the log rotated, the first available byte can move past our request.
                    let base = if from > after {
                        *from
                    } else {
                        self.fleet.page.as_ref().map_or(*from, |page| page.base)
                    };
                    self.fleet.page_request = None;
                    self.fleet.page = Some(LogPage {
                        base,
                        from: *from,
                        next: *next,
                        len: *len,
                        text: text.clone(),
                    });
                    return;
                }
                if self.fleet.reading.as_ref().is_some_and(|(r, _)| r == request) {
                    self.fleet.reading = None;
                    let lines = self.fleet.logs.entry(build.clone()).or_default();
                    let had = self.fleet.read.get(build).copied().unwrap_or(0);
                    if *from > had {
                        lines.push("…".into());
                    }
                    if *from >= had || lines.is_empty() {
                        append_lines(lines, text);
                    }
                    self.fleet.read.insert(build.clone(), *next);
                    if next > from {
                        self.read_build_log(Some(*len));
                    }
                }
            }
            Update::Failed { request, error, .. } => {
                if self
                    .fleet
                    .page_request
                    .as_ref()
                    .is_some_and(|(r, _)| r == request)
                {
                    self.fleet.page_request = None;
                }
                if self.fleet.reading.as_ref().is_some_and(|(r, _)| r == request) {
                    self.fleet.reading = None;
                }
                if matches!(
                    update,
                    Update::Failed {
                        command: Some(ftll_protocol::Command::Build(_)),
                        ..
                    }
                ) {
                    self.fleet.error = Some(error.message.clone());
                }
            }
            _ => {}
        }
    }

    /// Fills the Devices tab with `lease`'s mirror, or goes back to the cards.
    pub fn focus_device(&mut self, lease: Option<String>) {
        self.fleet.focus = lease;
    }
}

/// Appends `text` to `lines`, whose last line is the one still being written: a page that cut a
/// line off goes on with it. Keeps the last [`LOG_LINES`].
fn append_lines(lines: &mut Vec<String>, text: &str) {
    let mut parts = text.split('\n');
    match (parts.next(), lines.last_mut()) {
        (Some(first), Some(last)) => last.push_str(first),
        (Some(first), None) => lines.push(first.to_owned()),
        (None, _) => {}
    }
    lines.extend(parts.map(str::to_owned));
    if lines.len() > LOG_LINES {
        let drop = lines.len() - LOG_LINES;
        lines.drain(..drop);
    }
}
