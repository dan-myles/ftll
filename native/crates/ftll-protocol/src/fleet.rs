//! Build hosts, device hosts, builds and device leases (unit F1, [docs/FLEET.md]).
//!
//! A machine **runs threads** (on unless turned off), offers **builds**, **devices**, any mix of
//! the three, or none. A build and simulator machine turns threads off, so agents' threads stay
//! on thread satellites and send their builds and simulators to it. It advertises what it can do as
//! labels (`os=macos`, `xcode=16.4`, `android-sdk=35`), some detected and some set by an admin; a
//! build or a lease names the labels it needs and goes to a host that has them all, the rule
//! GitHub's `runs-on` and Buildkite's agent tags use.
//!
//! [docs/FLEET.md]: https://github.com/dan-myles/ftll/blob/main/docs/FLEET.md

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::ids::{MachineId, ThreadId};

/// The most labels one machine carries.
pub const MAX_LABELS: usize = 32;
/// The longest label, key and value together.
pub const MAX_LABEL_LEN: usize = 64;
/// The most builds one host runs at once.
pub const MAX_BUILD_SLOTS: u32 = 16;

/// The settings that make a machine a thread satellite, a build host or a device host, set per
/// machine. A machine that has none of them set yet takes its pairing's [`Duty`]s when it first
/// registers.
pub const THREADS: &str = "fleet.threads";
/// Maximum number of threads admitted at once on a machine. Absent or zero means unlimited.
pub const THREAD_SLOTS: &str = "threads.slots";
/// Draining: no new thread, build or lease goes to the machine; what runs there finishes.
pub const CORDON: &str = "fleet.cordon";
pub const BUILD: &str = "fleet.build";
pub const BUILD_SLOTS: &str = "fleet.build_slots";
pub const DEVICES: &str = "fleet.devices";
pub const LABELS: &str = "fleet.labels";
// Baku (B1)
/// The setting that makes a machine a 3D host, and how many scenes it holds at once.
pub const THREE_D: &str = "fleet.3d";
pub const THREE_D_SLOTS: &str = "fleet.3d_slots";
/// The most scenes one 3D host holds at once.
pub const MAX_THREE_D_SLOTS: u32 = 8;

/// The labels a person typed, separated by spaces or commas.
pub fn parse_labels(text: &str) -> Result<Vec<Label>, String> {
    let mut labels: Vec<Label> = Vec::new();
    for word in text.split([' ', ',']).filter(|w| !w.is_empty()) {
        let label = Label::parse(word)
            .ok_or_else(|| format!("{word} isn't a label: use key or key=value, lowercase"))?;
        if !labels.contains(&label) {
            labels.push(label);
        }
    }
    if labels.len() > MAX_LABELS {
        return Err(format!("A machine takes at most {MAX_LABELS} labels"));
    }
    Ok(labels)
}

/// What `machine` offers, from the settings it runs with.
pub fn roles(values: &crate::settings::Values, machine: &MachineId) -> Roles {
    let get = |key| values.resolve(key, Some(machine), None).value;
    Roles {
        threads: get(THREADS).as_bool().unwrap_or(true),
        thread_slots: get(THREAD_SLOTS)
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n > 0),
        build: get(BUILD).as_bool().unwrap_or(false),
        build_slots: get(BUILD_SLOTS)
            .as_u64()
            .map_or(1, |n| n.clamp(1, u64::from(MAX_BUILD_SLOTS)) as u32),
        devices: get(DEVICES).as_bool().unwrap_or(false),
        // Baku (B1)
        three_d: get(THREE_D).as_bool().unwrap_or(true),
        three_d_slots: get(THREE_D_SLOTS)
            .as_u64()
            .map_or(2, |n| n.clamp(1, u64::from(MAX_THREE_D_SLOTS)) as u32),
        cordon: get(CORDON).as_bool().unwrap_or(false),
    }
}

/// Detected labels and a person's together, sorted, a person's winning a key both have.
pub fn merge(detected: &[Label], typed: &[Label]) -> Vec<Label> {
    let mut all: Vec<Label> = typed.to_vec();
    for label in detected {
        if !all.iter().any(|l| l.key == label.key) {
            all.push(label.clone());
        }
    }
    all.sort_by(|a, b| a.key.cmp(&b.key).then(a.value.cmp(&b.value)));
    all.truncate(MAX_LABELS);
    all
}

/// One label: `key`, or `key=value`. Keys are lowercase ASCII letters, digits and `-`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Label {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Found on the machine rather than set by a person.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub detected: bool,
}

impl Label {
    pub fn new(key: &str, value: Option<&str>) -> Self {
        Self {
            key: key.to_owned(),
            value: value.map(str::to_owned),
            detected: false,
        }
    }

    pub fn detected(key: &str, value: Option<&str>) -> Self {
        Self {
            detected: true,
            ..Self::new(key, value)
        }
    }

    /// `key` or `key=value`, as a person types it.
    pub fn parse(text: &str) -> Option<Self> {
        let (key, value) = match text.split_once('=') {
            Some((key, value)) => (key, Some(value)),
            None => (text, None),
        };
        let key_ok = !key.is_empty()
            && key
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        let value_ok = value.is_none_or(|v| {
            !v.is_empty() && v.bytes().all(|b| b.is_ascii_graphic() && b != b'=' && b != b',')
        });
        (key_ok && value_ok && text.len() <= MAX_LABEL_LEN).then(|| Self::new(key, value))
    }
}

impl std::fmt::Display for Label {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.value {
            Some(value) => write!(f, "{}={value}", self.key),
            None => f.write_str(&self.key),
        }
    }
}

/// What a machine offers the fleet, as an admin set it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Roles {
    /// New threads may be placed here. On unless turned off: a build and simulator machine
    /// turns it off. Threads already here stay.
    #[serde(default = "on")]
    pub threads: bool,
    /// Concurrent threads, unlimited when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_slots: Option<u32>,
    /// Runs builds for agents on any machine.
    pub build: bool,
    /// How many builds at once, 1 to [`MAX_BUILD_SLOTS`].
    pub build_slots: u32,
    /// Hosts simulators, emulators and enrolled phones through Simlock.
    pub devices: bool,
    // Baku (B1)
    /// Holds 3D scenes for agents on any machine, through Baku.
    #[serde(default, rename = "3d")]
    pub three_d: bool,
    /// How many scenes at once, 1 to [`MAX_THREE_D_SLOTS`].
    #[serde(default, rename = "3d_slots")]
    pub three_d_slots: u32,
    /// Draining: takes no new thread, build or lease, while what runs there finishes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cordon: bool,
}

fn on() -> bool {
    true
}

impl Default for Roles {
    fn default() -> Self {
        Self {
            threads: true,
            thread_slots: None,
            build: false,
            build_slots: 1,
            devices: false,
            // Baku (B1): as its derived default was.
            three_d: false,
            three_d_slots: 0,
            cordon: false,
        }
    }
}

impl Roles {
    pub fn full(&self, running_threads: u32) -> bool {
        self.thread_slots.is_some_and(|limit| running_threads >= limit)
    }

    /// A machine that does builds or devices and runs no threads: where agents' builds and
    /// simulators go first, so thread satellites keep their own compute.
    pub fn dedicated(&self) -> bool {
        !self.threads && (self.build || self.devices)
    }
}

/// What a machine is paired or joins for: the roles to turn on when it first registers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Duty {
    #[serde(rename = "threads")]
    Threads,
    #[serde(rename = "builds")]
    Builds,
    #[serde(rename = "devices")]
    Devices,
    /// Baku's live 3D previews (B1).
    #[serde(rename = "3d")]
    ThreeD,
}

impl Duty {
    pub const ALL: [Duty; 4] = [Duty::Threads, Duty::Builds, Duty::Devices, Duty::ThreeD];

    pub fn name(self) -> &'static str {
        match self {
            Duty::Threads => "threads",
            Duty::Builds => "builds",
            Duty::Devices => "devices",
            Duty::ThreeD => "3d",
        }
    }
}

/// The presets a machine is paired or joins as: `thread-satellite` runs threads and sends its
/// builds and simulators elsewhere; `build-machine` builds, hosts devices and 3D where it can, and
/// runs no threads.
pub const PRESETS: [(&str, &[Duty]); 2] = [
    ("thread-satellite", &[Duty::Threads, Duty::ThreeD]),
    ("build-machine", &[Duty::Builds, Duty::Devices, Duty::ThreeD]),
];

/// `thread-satellite`, `build-machine`, or duties by name: `threads,builds,devices,3d`.
pub fn parse_duties(text: &str) -> Result<Vec<Duty>, String> {
    if let Some((_, duties)) = PRESETS.iter().find(|(name, _)| *name == text) {
        return Ok(duties.to_vec());
    }
    let mut duties = Vec::new();
    for word in text.split([',', ' ']).filter(|w| !w.is_empty()) {
        let duty = Duty::ALL
            .into_iter()
            .find(|d| d.name() == word)
            .ok_or_else(|| format!("{word} isn't a role: use threads, builds, devices or 3d"))?;
        if !duties.contains(&duty) {
            duties.push(duty);
        }
    }
    duties.sort();
    Ok(duties)
}

/// The duties a machine starts with: what its pairing granted, narrowed by what it asked for when
/// it joined. `None` when neither said, so its roles stay at their defaults.
pub fn settle(granted: Option<&[Duty]>, asked: Option<&[Duty]>) -> Option<Vec<Duty>> {
    match (granted, asked) {
        (Some(granted), Some(asked)) => Some(granted.iter().copied().filter(|d| asked.contains(d)).collect()),
        (Some(one), None) | (None, Some(one)) => Some(one.to_vec()),
        (None, None) => None,
    }
}

/// The role settings `duties` come to on a machine with `labels`: threads, builds and devices on
/// or off, devices only where Xcode or the Android SDK is. 3D is Baku's own (B1) and on by default
/// where it can run, so it writes nothing here.
pub fn duty_settings(duties: &[Duty], labels: &[Label]) -> Vec<(&'static str, bool)> {
    let has = |key: &str| labels.iter().any(|l| l.key == key);
    let mac = labels
        .iter()
        .any(|l| l.key == "os" && l.value.as_deref() == Some("macos"));
    let can_host = (mac && has("xcode")) || has("android-sdk");
    vec![
        (THREADS, duties.contains(&Duty::Threads)),
        (BUILD, duties.contains(&Duty::Builds)),
        (DEVICES, duties.contains(&Duty::Devices) && can_host),
    ]
}

/// Fleet work that leaves the thread's machine when it can.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    Build,
    Device,
}

/// Where a build ran or a device is leased, and why, as a person reads it: "forge, the build
/// machine", "studio, a device host", "laptop, this thread's own machine: no other could take it".
pub fn ran_on(name: &str, roles: &Roles, own: bool, work: Work) -> String {
    let kind = match work {
        Work::Build => "build",
        Work::Device => "simulator",
    };
    if own {
        format!("{name}, this thread's own machine: no other {kind} machine could take it")
    } else if roles.dedicated() {
        format!("{name}, the {kind} machine")
    } else {
        match work {
            Work::Build => format!("{name}, a build host"),
            Work::Device => format!("{name}, a device host"),
        }
    }
}

/// What a host has and offers: its roles, labels, and how full it is.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Host {
    pub roles: Roles,
    /// Detected and set labels together, sorted.
    #[serde(default)]
    pub labels: Vec<Label>,
    /// Builds running now.
    #[serde(default)]
    pub builds_running: u32,
    /// Devices leased now, and how many the host's Simlock can hold.
    #[serde(default)]
    pub devices_leased: u32,
    #[serde(default)]
    pub device_capacity: u32,
    // Baku (B1)
    /// 3D scenes open now.
    #[serde(default)]
    pub scenes_open: u32,
    /// Each role and tool here: available, off, unavailable, installing or failed, with why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capabilities: Vec<Capability>,
    /// What keeps a role from working, in words: "Xcode isn't installed", "Simlock isn't answering".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<String>,
}

/// Where a build is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildState {
    Queued,
    /// The host is receiving the caller's tree.
    Syncing,
    Running,
    Succeeded,
    Failed,
    Cancelled,
    /// Its host went away for longer than the build's timeout.
    Lost,
}

impl BuildState {
    pub fn is_done(self) -> bool {
        matches!(
            self,
            BuildState::Succeeded | BuildState::Failed | BuildState::Cancelled | BuildState::Lost
        )
    }
}

/// A file a build left behind, kept on its host by content hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    /// Relative to the build's work tree.
    pub path: String,
    pub size: u64,
    pub blob: crate::lane::BlobId,
    // Builds (F2)
    /// A folder (an `.app` bundle), packed into the blob; placing it unpacks it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dir: bool,
}

/// The last target count the build tool printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildProgress {
    pub completed: u32,
    pub total: u32,
}

/// One build, as the commander keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Build {
    pub id: String,
    pub thread: ThreadId,
    /// The host it runs on, once placed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<MachineId>,
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<BuildProgress>,
    /// The labels it asked for, as typed: `os=macos`, `xcode>=16` ([`crate::build::Want`]).
    #[serde(default)]
    pub labels: Vec<String>,
    /// The commit it builds, once its tree is read, and whether uncommitted changes rode along.
    #[serde(default)]
    pub commit: String,
    #[serde(default)]
    pub dirty: bool,
    pub state: BuildState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    pub queued_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<Millis>,
    #[serde(default)]
    pub artifacts: Vec<Artifact>,
    /// The log's length so far.
    #[serde(default)]
    pub log_len: u64,
    // Builds (F2)
    /// The project whose code it builds.
    pub project: crate::ids::ProjectId,
    /// Why it failed or was lost, when FTLL knows and the command's own log doesn't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// A cancel was asked for and its host hasn't confirmed it yet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cancelling: bool,
}

/// A device platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    Ios,
    Android,
}

/// One device leased to a thread through its host's Simlock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lease {
    /// FTLL's id, also Simlock's `leaseId`: `ftll-<thread>-<n>`.
    pub id: String,
    pub thread: ThreadId,
    pub host: MachineId,
    pub platform: Platform,
    /// "iPhone 16 Pro", "Pixel 9".
    pub model: String,
    /// "18.4", "35".
    pub os: String,
    #[serde(default)]
    pub physical: bool,
    pub since: Millis,
    /// When Simlock frees it unless renewed.
    pub expires: Millis,
}

/// Builds across the fleet for the Builds tab, on [`crate::machine::Fleet::activity`]; leases
/// ride `Fleet::leases` (F1), so the commander leaves `leases` here empty.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Activity {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub builds: Vec<Build>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leases: Vec<Lease>,
}

impl Activity {
    pub fn is_empty(&self) -> bool {
        self.builds.is_empty() && self.leases.is_empty()
    }
}

// Builds (F2): label requirements, GitHub's `runs-on` rule with version comparison.
/// One label requirement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Want {
    /// `key`: the host has the label, with any value.
    Has(String),
    /// `key=value`.
    Is(String, String),
    /// `key>=version`, compared part by part as numbers where both parts are.
    AtLeast(String, String),
}

impl Want {
    pub fn parse(text: &str) -> Result<Self, String> {
        let bad = || format!("{text} isn't a label requirement: use key, key=value or key>=version");
        let key_ok = |key: &str| {
            !key.is_empty()
                && key
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        };
        let value_ok =
            |v: &str| !v.is_empty() && v.bytes().all(|b| b.is_ascii_graphic() && b != b'=' && b != b',');
        if text.len() > crate::fleet::MAX_LABEL_LEN + 1 {
            return Err(bad());
        }
        if let Some((key, version)) = text.split_once(">=") {
            return (key_ok(key) && value_ok(version))
                .then(|| Want::AtLeast(key.to_owned(), version.to_owned()))
                .ok_or_else(bad);
        }
        match text.split_once('=') {
            Some((key, value)) => (key_ok(key) && value_ok(value))
                .then(|| Want::Is(key.to_owned(), value.to_owned()))
                .ok_or_else(bad),
            None => key_ok(text).then(|| Want::Has(text.to_owned())).ok_or_else(bad),
        }
    }

    /// Whether `labels` meet this requirement.
    pub fn met_by(&self, labels: &[Label]) -> bool {
        labels.iter().any(|label| match self {
            Want::Has(key) => &label.key == key,
            Want::Is(key, value) => &label.key == key && label.value.as_deref() == Some(value),
            Want::AtLeast(key, version) => {
                &label.key == key
                    && label
                        .value
                        .as_deref()
                        .is_some_and(|have| compare_versions(have, version).is_ge())
            }
        })
    }
}

/// Whether `labels` meet every one of `wants`.
pub fn matches(wants: &[Want], labels: &[Label]) -> bool {
    wants.iter().all(|want| want.met_by(labels))
}

/// `16.4` against `16`: part by part, numbers as numbers, a missing part as 0.
pub fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let parts = |v: &str| v.split(['.', '-']).map(str::to_owned).collect::<Vec<_>>();
    let (a, b) = (parts(a), parts(b));
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).map_or("0", String::as_str);
        let y = b.get(i).map_or("0", String::as_str);
        let order = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(x), Ok(y)) => x.cmp(&y),
            _ => x.cmp(y),
        };
        if order.is_ne() {
            return order;
        }
    }
    std::cmp::Ordering::Equal
}

// Devices (F1): leases through each device host's Simlock (docs/FLEET.md §4).

/// The Simlock FTLL installs and speaks.
pub const SIMLOCK_VERSION: &str = "0.11.0";
/// The most of a device command's stdout and of its stderr an agent gets back, from the end.
pub const MAX_RUN_OUTPUT: usize = 32 * 1024;
/// The most arguments one device command takes.
pub const MAX_RUN_ARGS: usize = 64;
/// The tools a device command may run, as Simlock's `exec` allows them.
pub const RUN_TOOLS: [&str; 3] = ["simctl", "adb", "devicectl"];
/// How long a lease lives without a renewal, as FTLL asks Simlock for it.
pub const LEASE_TTL_MS: u64 = 15 * 60 * 1000;

/// A lease id FTLL makes: `ftll-<thread>-<n>`, which Simlock takes as its own `leaseId` (1 to 64
/// ASCII letters, digits, `-` or `_`, starting with a letter or digit). Thread ids that carry
/// other characters have them replaced with `_`.
pub fn lease_id(thread: &ThreadId, n: u32) -> String {
    let thread: String = thread
        .as_str()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(48)
        .collect();
    format!("ftll-{thread}-{n}")
}

/// What a lease asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceAsk {
    pub platform: Platform,
    /// An exact model ("iPhone 16 Pro"), or the host's default phone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// An exact version or a range (`>=18`), as Simlock reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
    /// An enrolled phone rather than a simulator.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub physical: bool,
}

/// A device command's outcome: the command's own answer, not a failure of FTLL's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ran {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    /// Some output was cut to [`MAX_RUN_OUTPUT`].
    #[serde(default)]
    pub truncated: bool,
}

/// What the commander asks a device host's satellite, on that satellite's own link. Wire names
/// are dotted under `device.`. A satellite takes them only from the commander it dialed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Device {
    /// The models and runtimes the host's Simlock can lease. Replies [`Reply::Catalog`].
    #[serde(rename = "device.catalog")]
    Catalog,
    /// Lease a device as `lease` for `thread`, waiting while Simlock boots it. Asking again for
    /// the same `lease` answers the lease it already is. Replies [`Reply::Leased`].
    #[serde(rename = "device.lease")]
    Lease {
        lease: String,
        thread: ThreadId,
        ask: DeviceAsk,
    },
    /// Push the lease's end out by [`LEASE_TTL_MS`]. Replies [`Reply::Renewed`].
    #[serde(rename = "device.renew")]
    Renew { lease: String },
    /// Give the device back; a lease already gone is released too. Replies `Accepted`.
    #[serde(rename = "device.release")]
    Release { lease: String },
    /// Run one `simctl`, `adb` or `devicectl` command against the lease's device, Simlock filling
    /// the device in. Replies [`Reply::Ran`].
    #[serde(rename = "device.run")]
    Run {
        lease: String,
        tool: String,
        args: Vec<String>,
    },
    /// The FTLL leases the host's Simlock holds now, by id. Replies [`Reply::Held`].
    #[serde(rename = "device.held")]
    Held,
    /// Install `tool` on this machine: the pinned Simlock, started, with a token for FTLL; or
    /// (B1) the pinned Baku. Replies [`Reply::SetUp`] with what each step did.
    #[serde(rename = "device.setup")]
    Setup {
        #[serde(default)]
        tool: Tool,
    },
}

/// What an app asks the commander about devices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// Give a leased device back now, whichever thread holds it. Replies `Accepted`.
    #[serde(rename = "fleet.release")]
    Release { lease: String },
    /// Install `tool` on `machine`, as an admin confirmed: Simlock on a device host, started;
    /// or (B1) Baku on any machine it runs on. Replies [`Reply::SetUp`].
    #[serde(rename = "fleet.setup")]
    Setup {
        machine: MachineId,
        #[serde(default)]
        tool: Tool,
    },
}

// Baku (B1, docs/FLEET.md §9)
/// What `fleet.setup` installs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    /// Simlock, for a device host (§4.2).
    #[default]
    Simlock,
    /// Baku, the headless Blender agents model with (§9.2).
    Baku,
}

/// The free disk Baku needs before FTLL installs it: 778 MB installed, plus room to unpack and for
/// scenes and renders.
pub const BAKU_MIN_FREE: u64 = 5 * 1000 * 1000 * 1000;

/// One role or tool on one machine (B1 and F1, docs/FLEET.md §9.2), as the commander works it
/// out from the machine's platform, detected labels, settings and reported [`ToolState`]s.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capability {
    /// A role (`threads`, `builds`, `devices`, `ios`, `android`, `3d`) or a tool (`baku`,
    /// `simlock`, `executor`).
    pub key: String,
    pub state: CapState,
    /// One line: why it is unavailable or failed, or what is happening.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The installed version, for a tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// Where a role or tool stands on a machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapState {
    Available,
    /// Possible here, and switched off.
    Off,
    /// Not possible here: the platform, a missing toolchain, the disk.
    Unavailable,
    /// A tool installing itself.
    Installing,
    /// A tool whose install failed.
    Failed,
}

/// What a satellite says about a tool it installs itself (`machine.tools`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolState {
    pub tool: Tool,
    pub state: CapState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// The Baku FTLL installs and expects.
pub const BAKU_VERSION: &str = "0.6.1";
/// Baku's installer, from the pinned version's GitHub release.
pub const BAKU_INSTALLER: &str = "https://github.com/anomalyco/baku/releases/download/v0.6.1/install.sh";
/// That installer's SHA-256: FTLL runs no other. It checks the release's signature itself.
pub const BAKU_INSTALLER_SHA256: &str = "7c192c89b04358efd33bfaaa131deefee0cec7ca9c8aee64cc4dd294784459f8";

/// Replies to [`Device`] and [`Command`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "device.catalog")]
    Catalog { catalog: serde_json::Value },
    #[serde(rename = "device.leased")]
    Leased { lease: Lease },
    #[serde(rename = "device.renewed")]
    Renewed { expires: Millis },
    #[serde(rename = "device.ran")]
    Ran { ran: Ran },
    #[serde(rename = "device.held")]
    Held { leases: Vec<String> },
    #[serde(rename = "device.set_up")]
    SetUp { steps: Vec<String> },
    /// The answer to [`crate::Request::DeviceWatch`].
    #[serde(rename = "device.watching")]
    Watching { ticket: crate::lane::LaneTicket },
}

// The mirror (F1, docs/FLEET.md §5): what goes up a screen lane.

/// The longest input message on a screen lane.
pub const MAX_INPUT: usize = 64 * 1024;

/// A touch's phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Touch {
    Begin,
    Move,
    End,
}

/// A hardware button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    Home,
    AppSwitcher,
    Lock,
    Back,
}

/// One input message for a device, in device pixels. Simlock's input socket takes each as one tag
/// byte and JSON ([`Input::simlock`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Input {
    Touch {
        phase: Touch,
        x: f32,
        y: f32,
    },
    Button {
        button: Button,
    },
    Scroll {
        dx: f32,
        dy: f32,
        x: f32,
        y: f32,
    },
    /// A key by its USB HID usage.
    Key {
        down: bool,
        usage: u32,
    },
    Orientation {
        orientation: String,
    },
}

impl Input {
    /// Simlock's message: its tag byte, then its JSON.
    pub fn simlock(&self) -> Vec<u8> {
        let (tag, body) = match self {
            Input::Touch { phase, x, y } => (
                3,
                serde_json::json!({ "kind": "touch", "type": match phase { Touch::Begin => "begin", Touch::Move => "move", Touch::End => "end" }, "x": x, "y": y }),
            ),
            Input::Button { button } => (
                4,
                serde_json::json!({ "kind": "button", "button": match button {
                    Button::Home => "home", Button::AppSwitcher => "app_switcher", Button::Lock => "lock", Button::Back => "back" } }),
            ),
            Input::Key { down, usage } => (
                6,
                serde_json::json!({ "kind": "key", "type": if *down { "down" } else { "up" }, "usage": usage }),
            ),
            Input::Orientation { orientation } => (
                7,
                serde_json::json!({ "kind": "orientation", "orientation": orientation }),
            ),
            Input::Scroll { dx, dy, x, y } => (
                11,
                serde_json::json!({ "kind": "scroll", "dx": dx, "dy": dy, "x": x, "y": y }),
            ),
        };
        let mut bytes = vec![tag];
        bytes.extend(body.to_string().into_bytes());
        bytes
    }

    /// This message as it goes up a screen lane: a 4-byte big-endian length, then its JSON.
    pub fn framed(&self) -> Vec<u8> {
        let json = serde_json::to_vec(self).unwrap_or_default();
        let mut bytes = (json.len() as u32).to_be_bytes().to_vec();
        bytes.extend(json);
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::{Label, lease_id, merge, parse_labels};

    #[test]
    fn lease_ids_are_ones_simlock_takes() {
        let id = lease_id(&"t-01HX/odd id".into(), 2);
        assert_eq!(id, "ftll-t-01HX_odd_id-2");
        let long = lease_id(&"a".repeat(200).as_str().into(), 9);
        assert!(long.len() <= 64, "{}", long.len());
    }

    #[test]
    fn typed_labels_win_over_detected_ones_and_bad_ones_are_refused() {
        let typed = parse_labels("gpu, xcode=15.4 gpu").unwrap();
        assert_eq!(typed.len(), 2, "duplicates fold");
        let detected = [
            Label::detected("xcode", Some("16.4")),
            Label::detected("os", Some("macos")),
        ];
        let all: Vec<String> = merge(&detected, &typed).iter().map(Label::to_string).collect();
        assert_eq!(all, ["gpu", "os=macos", "xcode=15.4"]);
        assert!(parse_labels("GPU").is_err());
    }

    #[test]
    fn labels_parse_as_people_type_them() {
        assert_eq!(Label::parse("gpu"), Some(Label::new("gpu", None)));
        assert_eq!(
            Label::parse("xcode=16.4").map(|l| l.to_string()),
            Some("xcode=16.4".to_owned())
        );
        for bad in ["", "GPU", "a=", "=b", "a=b=c", "a b", "a=b,c"] {
            assert_eq!(Label::parse(bad), None, "{bad}");
        }
    }
}
