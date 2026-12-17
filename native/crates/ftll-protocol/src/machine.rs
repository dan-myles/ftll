//! Machines: the satellites a commander knows, and what each says about itself on its link.
//!
//! A satellite dials its commander (`Hello.role = satellite`) and, on every new link, sends an
//! [`Uplink::Register`] request naming its machine and log. The commander records it in its
//! registry (a [`Machine`], changed only by [`Event`]s in the commander's log), then asks the
//! satellite for its log with [`crate::Request::SubscribeLog`] to keep its mirror current. Load
//! arrives as [`UplinkNotice::Load`] every few seconds and is not logged.
//!
//! Wire names are dotted under `machine.`, as every subject's are.
//!
//! **Devices** (the second half) are the machines and apps a commander has paired: who may link,
//! in which role, with which [`Scope`]s. A device presents a [`Credential`] in `Hello.auth`.
//! Their wire names are dotted under `device.`.

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::ids::{LogId, MachineId};
use crate::link::Role;

/// One machine in the commander's registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Machine {
    pub id: MachineId,
    /// What the machine calls itself, from its link's `Hello`.
    pub name: String,
    /// `macos`, `linux`, `windows`: Rust's `std::env::consts::OS`.
    pub os: String,
    pub arch: String,
    /// Its build, such as `ftll 0.1.0`.
    pub software: String,
    /// The satellite's event log the commander mirrors. A wiped satellite comes back with a new
    /// one; the old mirror stays readable.
    pub log: LogId,
    pub status: MachineStatus,
    /// When the commander last heard from it: the end of its last link, or now while online.
    pub last_seen: Millis,
    /// Construct time of the latest new batch committed for this log. Heartbeats don't advance it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_mirrored: Option<Millis>,
    /// Its latest heartbeat while online; `None` before the first and once offline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load: Option<Load>,
    /// How its link reaches the commander now, while online. Never in the log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<Route>,
    // Fleet UI
    /// What a person renamed it to on the commander ([`Command::Rename`]); `name` otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    // Recovery
    /// Its log went backwards (restored from an older backup): the commander's mirror is ahead
    /// of it, so nothing new is mirrored until the user re-mirrors it ([`Command::Remirror`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diverged: Option<Diverged>,
}

/// How a machine's log and the commander's mirror of it parted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diverged {
    /// Where the mirror stands.
    pub mirrored: crate::Seq,
    /// What the machine said, in a sentence.
    pub reason: String,
}

impl Machine {
    /// What the app calls it: the name a person gave it, or its own.
    pub fn display_name(&self) -> &str {
        self.label.as_deref().unwrap_or(&self.name)
    }
}

/// How a link's bytes reach the commander.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    /// In the commander's own process, or over this machine's loopback.
    Local,
    /// Straight across the local network.
    Lan,
    /// Straight across the internet or a VPN.
    Direct,
    /// Through a relay, which sees only ciphertext: one the user runs.
    Relayed,
    /// Through the commander's own relay.
    RelayedCommander,
    /// Through n0's free public relays.
    RelayedN0,
    // SSH bootstrap (P2)
    /// Over an SSH session the commander keeps open (`ftll machines add --ssh`).
    Ssh,
}

impl Route {
    pub fn name(self) -> &'static str {
        match self {
            Route::Local => "local",
            Route::Lan => "lan",
            Route::Direct => "direct",
            Route::Relayed => "relayed",
            Route::RelayedCommander => "relayed via the construct",
            Route::RelayedN0 => "relayed via n0",
            // SSH bootstrap (P2)
            Route::Ssh => "over ssh",
        }
    }
}

/// How the commander takes links from other machines, for `ftll doctor` and `ftll machines`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Network {
    /// What pairing links name: `iroh` or `tcp`.
    pub transport: String,
    /// The commander's iroh key, when it runs iroh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    /// `commander`, `n0`, a relay's URL, or `off`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay: Option<String>,
    /// The relay URL the commander's endpoint uses, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_url: Option<String>,
    /// Whether the commander's endpoint is connected to its relay now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_connected: Option<bool>,
    /// Why the relay connection last failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_error: Option<String>,
    /// The direct addresses pairing links carry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addrs: Vec<String>,
    /// Every live link from another machine or app, and its route.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<LinkRoute>,
    /// What stops other machines from reaching this commander, in a sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    // Dogfood follow-ups (F3)
    /// Who can reach the commander now; `None` when it listens on one address of its own
    /// (`--listen ADDR`), or the reply is from before this was known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach: Option<Reach>,
    /// Why [`Command::Reach`] can't change it, in a sentence: the command line chose
    /// (`--listen lan`), or the listener was handed over. `None` when the app may.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach_fixed: Option<String>,
}

// Dogfood follow-ups (F3)
/// Who can reach the commander: this machine alone (loopback), or other machines (every
/// interface; iroh finds a direct path over any of them, else relays through the commander).
/// `tailnet`, from before protocol 91, reads as `lan` (T1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    #[default]
    ThisMachine,
    #[serde(alias = "tailnet")]
    Lan,
}

impl Reach {
    pub const ALL: [Reach; 2] = [Reach::ThisMachine, Reach::Lan];

    /// The name `--listen` takes for it.
    pub fn listen_name(self) -> &'static str {
        match self {
            Reach::ThisMachine => "loopback",
            Reach::Lan => "lan",
        }
    }

    /// Whether another machine can reach the commander this way.
    pub fn outside(self) -> bool {
        self != Reach::ThisMachine
    }
}

/// One live link and how it travels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkRoute {
    /// The machine or device name from its handshake.
    pub name: String,
    pub role: Role,
    /// `iroh`, `tcp`, `tls` or `memory`.
    pub transport: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<Route>,
    /// The relay's URL, while relayed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay: Option<String>,
    /// How long it has been relayed with no direct path, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relayed_secs: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MachineStatus {
    Online,
    Offline,
}

/// How busy a machine is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Load {
    /// Runs going on it now.
    pub running_runs: u32,
    /// A thread can hold several runs but only occupies one slot.
    #[serde(default)]
    pub running_threads: u32,
}

/// What a satellite says about itself when its link comes up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registration {
    pub machine: MachineId,
    pub log: LogId,
    pub os: String,
    pub arch: String,
    pub software: String,
    pub load: Load,
    // Fleet UI
    /// Its agent backend as it stands when the link comes up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<BackendHealth>,
    // Build hosts and device mirrors (F1)
    /// What it found it has: OS, arch, toolchains (`xcode=16.4`, `android-sdk=35`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<crate::fleet::Label>,
    // Fleet roles (F1)
    /// The roles it joined for (`ftll join --as`/`--roles`), which narrow its pairing's. Applied
    /// as it registers while it has no roles of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fleet: Option<Vec<crate::fleet::Duty>>,
}

/// A request a satellite sends its commander, as the payload of a link request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "uplink")]
pub enum Uplink {
    /// Sent first on every link. Answered [`crate::Reply::Accepted`]; the commander then
    /// subscribes to the satellite's log.
    #[serde(rename = "machine.register")]
    Register(Registration),
    // Repos (G1)
    /// The upstream step of a git action the commander is currently forwarding to this machine.
    #[serde(rename = "repos.publish")]
    Publish(crate::repos::Publish),
    /// One step of the current git.publish request. Replies with the new repository key.
    #[serde(rename = "repos.create")]
    RepoCreate {
        request: crate::RequestId,
        project: crate::ProjectId,
        step: crate::repos::CreateStep,
    },
    /// Whether the commander can open GitHub pull requests. No token crosses the link.
    #[serde(rename = "repos.forge")]
    RepoForge,
    /// Refresh an existing checkout over the blob lane. The answer is the upstream branch tip.
    #[serde(rename = "repos.fetch")]
    RepoFetch {
        project: crate::ProjectId,
        reference: crate::repos::FetchRef,
        refresh: bool,
    },
    /// Review records, stack membership and patches. No endpoint or mutation comes from a satellite.
    #[serde(rename = "repos.review_read")]
    RepoReviewRead {
        project: crate::ProjectId,
        read: crate::repos::ReviewRead,
    },
    /// Only the owning machine can request the title and URL for a thread's issue.
    #[serde(rename = "repos.issue_read")]
    RepoIssueRead { thread: crate::ThreadId, number: u64 },
    /// Read a thread's pull request, including checks and comments. Replies `repos::PullRead`.
    #[serde(rename = "repos.pull_read")]
    RepoPullRead {
        project: crate::ProjectId,
        selector: crate::repos::PullSelector,
        fresh: bool,
    },
    // Agent tools
    /// An agent on this machine called one of FTLL's tools. Answered [`crate::Reply::ToolResult`].
    #[serde(rename = "hub.tool_call")]
    ToolCall(crate::tool::ToolCall),
    // FTLL Vault (K3). Only a placed host may fetch its own build's environment, once.
    #[serde(rename = "build.secrets")]
    BuildSecrets { build: String },
    /// How to reach the commander over iroh now: its key, relay and addresses. Answered
    /// [`crate::Reply::Reach`]. A satellite keeps it for its next dial.
    #[serde(rename = "machine.reach")]
    Reach,
    // Loadouts
    /// A skill file of the bundle the commander pushed, which this machine doesn't have yet.
    /// Answered [`crate::Reply::Blob`]; the bytes come on the ticket's lane.
    #[serde(rename = "config.blob")]
    ConfigBlob { blob: crate::lane::BlobId },
    // Executor
    /// An agent harness on this machine sent its `executor` MCP endpoint a request. Answered
    /// [`crate::Reply::ExecutorMcp`] with the commander's Executor's response.
    #[serde(rename = "executor.mcp")]
    ExecutorMcp(crate::executor::McpRequest),
    // Hub core
    /// What to set on `thread`'s session before its next turn: its project hub's context, or
    /// none for a thread whose project has no hub on. Answered [`crate::Reply::HubContext`].
    #[serde(rename = "hub.context")]
    HubContext { thread: crate::ThreadId },
    // Artifacts (H5)
    /// A file an agent here publishes as an artifact: the commander takes it on the ticket's lane
    /// as `blob.put` takes a client's, up to the artifact upload limit. Answered
    /// [`crate::Reply::Accepted`] once stored.
    #[serde(rename = "artifact.blob")]
    ArtifactBlob {
        blob: crate::lane::BlobId,
        size: u64,
        ticket: crate::lane::LaneTicket,
    },
    // BYOK (K1): logins this machine hands up, refreshed or broken. Untagged: each carries its
    // own dotted name under `uplink`.
    #[serde(untagged)]
    Credential(crate::credential::Uplink),
}

/// A notification a satellite sends its commander.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "notice")]
pub enum UplinkNotice {
    #[serde(rename = "machine.load")]
    Load(Load),
    // Loadouts
    /// A bundle this machine answered as waiting for a restart has now been taken.
    #[serde(rename = "config.applied")]
    ConfigApplied {
        rev: crate::config::Rev,
        hash: String,
        took: crate::config::Took,
    },
    // Fleet UI
    /// The agent backend's version and health, with each heartbeat.
    #[serde(rename = "machine.backend")]
    Backend(BackendHealth),
    // Build hosts and device mirrors (F1)
    /// The labels it detects changed (a toolchain installed or removed).
    #[serde(rename = "machine.labels")]
    Labels { labels: Vec<crate::fleet::Label> },
    // Baku (B1)
    /// The tools it installs itself (Baku) and where each stands, sent when that changes.
    #[serde(rename = "machine.tools")]
    Tools { tools: Vec<crate::fleet::ToolState> },
}

/// Machine commands a client sends its commander.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// Every machine the commander knows. Replies [`crate::Reply::Machines`].
    #[serde(rename = "machine.list")]
    List,
    /// How the commander takes links: its iroh key, relay and each live link's route. Replies
    /// [`crate::Reply::Network`].
    #[serde(rename = "machine.network")]
    Network,
    // Trust
    /// Every paired or pending device. Replies [`crate::Reply::Devices`]. Needs `admin`.
    #[serde(rename = "device.list")]
    DeviceList,
    /// A one-time pairing link for a new device in `role`, good for `ttl_secs` (15 minutes when
    /// `None`, a day at most). A client's link carries `scopes` (`read` and `operate` when
    /// empty). `host` overrides the address the link names. Replies [`crate::Reply::Pairing`].
    /// Needs `admin`.
    #[serde(rename = "device.pair")]
    DevicePair {
        role: Role,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        scopes: Vec<Scope>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ttl_secs: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host: Option<String>,
        /// `iroh` or `tcp`: which kind of link to hand out. The commander's own choice when
        /// `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        transport: Option<String>,
        // Fleet roles (F1)
        /// For a satellite: the roles it starts with (a preset's, or chosen), applied as it first
        /// registers. Its defaults when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fleet: Option<Vec<crate::fleet::Duty>>,
    },
    /// Admit a pending device, a client with `scopes` (`read` and `operate` when `None`).
    /// Replies [`crate::Reply::Device`]. Needs `admin`.
    #[serde(rename = "device.approve")]
    DeviceApprove {
        device: DeviceId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scopes: Option<Vec<Scope>>,
    },
    /// Forget a device's token and close its links, at once. Replies [`crate::Reply::Revoked`].
    /// Needs `admin`.
    #[serde(rename = "device.revoke")]
    DeviceRevoke { device: DeviceId },
    // Fleet UI
    /// Call `machine` `name` in the app from now on; an empty `name` goes back to the name the
    /// machine gives itself. Its id, and the name it links under, stay. Replies
    /// [`crate::Reply::Accepted`]. Needs `admin`.
    #[serde(rename = "machine.rename")]
    Rename { machine: MachineId, name: String },
    // Recovery
    /// Recovery: mirror a machine whose history went backwards ([`Machine::diverged`]) again,
    /// from its log's start. The old mirror is kept beside the new one, not deleted. Replies
    /// [`crate::Reply::Accepted`]. Needs `admin`.
    #[serde(rename = "machine.remirror")]
    Remirror { machine: MachineId },
    // Dogfood follow-ups (F3)
    /// Let `reach` reach the commander from now on: it listens again at once, keeps the links it
    /// has where it can (iroh links reconnect on their own), and keeps the choice for its next
    /// start. Refused when the command line chose (`--listen`). Replies
    /// [`crate::Reply::Network`] as it is after the change. Needs `admin`.
    #[serde(rename = "machine.reach")]
    Reach { reach: Reach },
    // SSH bootstrap (P2)
    /// Add the machine `target` names over SSH: copy `ftll` there, then link it over the SSH
    /// session, or install a service there that dials back by itself. Replies
    /// [`crate::Reply::Accepted`] once it has started (or joined the add already running for the
    /// same target); its steps and outcome arrive in [`Fleet::ssh`]. Needs `admin`.
    #[serde(rename = "machine.ssh_add")]
    SshAdd(SshAdd),
    /// Stop linking `machine` over SSH: the session closes and the commander stops opening it
    /// again. Its threads stay readable. Replies [`crate::Reply::Accepted`]. Needs `admin`.
    #[serde(rename = "machine.ssh_remove")]
    SshRemove { machine: MachineId },
    // Diagnostics (N3/S5)
    /// Run `ftll doctor` on `machine` (the home machine when `None`) and say what it found.
    /// Replies [`crate::Reply::Diagnosis`]. Needs `admin`: the findings name folders, keys and
    /// accounts.
    #[serde(rename = "machine.diagnose")]
    Diagnose {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<MachineId>,
    },
}

// Diagnostics (N3/S5)
/// The part of a machine's health a finding describes, when shown in the summary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingArea {
    Store,
    DeviceMirror,
}

/// One check `ftll doctor` made, in a sentence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<FindingArea>,
    pub verdict: crate::setup::Verdict,
    pub sentence: String,
    /// What FTLL can do about it itself, when it can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<Remedy>,
}

/// A fix FTLL runs for a finding, beside the command the sentence gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Remedy {
    /// `update.opencode` with `version`, the one FTLL runs.
    InstallOpencode { version: String },
}

/// What `ftll doctor` found on a machine, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnosis {
    pub machine: MachineId,
    /// Unix ms.
    pub at: i64,
    pub findings: Vec<Finding>,
}

// SSH bootstrap (P2)
/// The longest SSH target, in bytes.
pub const MAX_SSH_TARGET: usize = 255;
/// The longest remote data folder, in bytes.
pub const MAX_SSH_DIR: usize = 1024;
/// How many finished adds a fleet keeps showing.
pub const MAX_SSH_JOBS: usize = 8;

/// A machine to add over SSH.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SshAdd {
    /// What `ssh` takes: `user@host`, `host`, or a `Host` from the SSH config; `:port` at the end
    /// picks a port.
    pub target: String,
    /// Install a user service there that dials back on its own and survives the SSH session,
    /// instead of linking over the session.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub install: bool,
    /// Require the same build to be present already. Never copy a binary to this target.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_copy: bool,
    /// The name it joins as; the name its FTLL already goes by, else its host name, when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Its data folder there; `~/.ftll` when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
}

/// Reads an SSH target: `[user@]host[:port]`, an SSH config alias, or `[v6 address]:port`.
/// Returns what `ssh` is given and the port, if one was named.
pub fn ssh_target(target: &str) -> Result<(String, Option<u16>), String> {
    let target = target.trim();
    if target.is_empty() {
        return Err("Type the machine as user@host.".into());
    }
    if target.len() > MAX_SSH_TARGET {
        return Err(format!("An SSH target is at most {MAX_SSH_TARGET} characters."));
    }
    if target.starts_with('-') {
        return Err("An SSH target can't start with a dash.".into());
    }
    if target
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || "'\"`$;&|<>()\\".contains(c))
    {
        return Err("An SSH target is user@host, with no spaces or shell characters.".into());
    }
    let (user, host) = match target.rsplit_once('@') {
        Some((user, host)) if !user.is_empty() => (Some(user), host),
        Some(_) => return Err("Give a user before the @, or leave it out.".into()),
        None => (None, target),
    };
    let (host, port) = if let Some(rest) = host.strip_prefix('[') {
        let (address, after) = rest
            .split_once(']')
            .ok_or_else(|| "An address in brackets needs its closing ].".to_owned())?;
        match after.strip_prefix(':') {
            Some(port) => (address, Some(port)),
            None if after.is_empty() => (address, None),
            None => return Err("After ] comes only :port.".into()),
        }
    } else {
        match host.rsplit_once(':') {
            // More than one colon: a bare IPv6 address, with no port.
            Some((before, _)) if before.contains(':') => (host, None),
            Some((before, port)) => (before, Some(port)),
            None => (host, None),
        }
    };
    if host.is_empty() {
        return Err("Give a host after the @.".into());
    }
    let port = match port {
        Some(port) => Some(
            port.parse::<u16>()
                .ok()
                .filter(|port| *port > 0)
                .ok_or_else(|| format!("{port} is not a port."))?,
        ),
        None => None,
    };
    Ok((
        match user {
            Some(user) => format!("{user}@{host}"),
            None => host.to_owned(),
        },
        port,
    ))
}

/// One add over SSH, as the Machines screen follows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshJob {
    /// The target as it was asked for; one add runs per target at a time.
    pub target: String,
    pub install: bool,
    /// Require the same build to be present already. Never copy a binary to this target.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_copy: bool,
    /// The steps so far, in order; the last one is running until the add ends.
    pub steps: Vec<SshLine>,
    /// The machine it joins as, once known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<MachineId>,
    /// Whether it ended: online, or failed with [`SshJob::failure`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub done: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<SshFailure>,
    pub started: Millis,
}

/// A step of an add over SSH.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SshStep {
    /// Reaching the machine and finding its system and what FTLL it has.
    Reach,
    /// The remote build matched, so nothing was copied.
    Verified,
    /// Copying `ftll` there.
    Copy,
    /// Opening the link over the SSH session.
    Link,
    /// Pairing it and installing its service.
    Install,
    /// Waiting for it to register with the commander.
    Online,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    Running,
    Done,
    Failed,
}

/// One step and what it said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshLine {
    pub step: SshStep,
    pub state: StepState,
    /// What it does or did, in a sentence: "Copied ftll 0.1.0 for linux x86_64 (41 MB)".
    pub text: String,
    /// How far a copy has got, while it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transfer: Option<Transfer>,
}

/// Bytes of a copy sent so far, of all of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transfer {
    pub sent: u64,
    pub total: u64,
}

/// Why an add over SSH failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SshProblem {
    /// No answer: a wrong name, no network, or nothing listening for SSH.
    Unreachable,
    /// The machine refused the login.
    AuthRefused,
    /// SSH can't vouch for the machine's host key.
    HostKey,
    /// FTLL doesn't run on that system.
    UnsupportedPlatform,
    /// No `ftll` build for that system here to copy.
    NoBinary,
    /// The `ftll` there is newer than this commander's.
    RemoteNewer,
    /// Another machine in the fleet goes by the same name.
    NameTaken,
    /// It linked or installed, but never registered.
    NeverOnline,
    Other,
}

/// A failed add: what went wrong and what to do about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshFailure {
    pub problem: SshProblem,
    /// What went wrong, in a sentence.
    pub message: String,
    /// What to do about it, in a sentence; it introduces [`SshFailure::run`] when there is any.
    pub fix: String,
    /// Commands to run in a terminal, in order, one each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub run: Vec<String>,
    /// The last of what `ssh` or the machine said, when it said something.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
}

/// What happened to the registry, in the commander's log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event")]
pub enum Event {
    /// A machine linked for the first time, or came back with a different name, build or log.
    /// `machine` is its whole new state.
    #[serde(rename = "machine.registered")]
    Registered { machine: Machine },
    #[serde(rename = "machine.online")]
    Online { machine: MachineId, load: Load },
    #[serde(rename = "machine.offline")]
    Offline { machine: MachineId, last_seen: Millis },
    // Fleet UI
    /// A person renamed it; `None` went back to its own name.
    #[serde(rename = "machine.renamed")]
    Renamed {
        machine: MachineId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    // Recovery
    /// Recovery: its log went backwards; the mirror stops following it.
    #[serde(rename = "machine.diverged")]
    Diverged { machine: MachineId, diverged: Diverged },
    /// Recovery: the user had it mirrored again from its log's start.
    #[serde(rename = "machine.remirrored")]
    Remirrored { machine: MachineId },
}

// Trust

/// A paired or pending device, as the commander names it: `dev_` and base32.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DeviceId(pub String);

impl DeviceId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for DeviceId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for DeviceId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

/// What a client may do. Scopes only narrow: a device never gains one after pairing, and `read`
/// comes with every client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Follow the shell and threads, read diffs and blobs, search.
    Read,
    /// Send messages, answer approvals, interrupt, manage threads and projects, terminals.
    Operate,
    /// Pair, approve and revoke devices; config and secrets.
    Admin,
}

impl Scope {
    pub const ALL: [Scope; 3] = [Scope::Read, Scope::Operate, Scope::Admin];

    pub fn name(self) -> &'static str {
        match self {
            Scope::Read => "read",
            Scope::Operate => "operate",
            Scope::Admin => "admin",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|scope| scope.name() == text)
    }
}

impl std::fmt::Display for Scope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceStatus {
    /// Asked to join without a code; a person must approve it.
    Pending,
    Active,
}

/// A device the commander knows. Its token is never here: the commander keeps only its hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub id: DeviceId,
    /// What it called itself when it paired: a satellite's machine name, an app's device name.
    pub name: String,
    /// `client` or `satellite`.
    pub role: Role,
    /// A client's scopes; empty for a satellite, which has one fixed set.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<Scope>,
    pub status: DeviceStatus,
    pub created: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<Millis>,
    /// A pending device's six-word comparison phrase, which the device shows too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phrase: Option<String>,
    /// Its links open now.
    #[serde(default)]
    pub links: u32,
    /// Its iroh key, once it has linked over iroh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
}

/// The answer to [`Command::DevicePair`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pairing {
    /// `ftll://<host>:<port>/#<code>.<fingerprint>`. Holds a secret until it is used or expires.
    pub link: String,
    pub role: Role,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<Scope>,
    pub expires: Millis,
    /// The commander's certificate fingerprint, which the link pins.
    pub fingerprint: String,
    /// Why another machine may not reach the link's address, when that is likely.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

/// What a dialer puts in `Hello.auth`: `<kind>:<secret>`.
///
/// - `local:<token>`: the token in the commander's `local.token`, readable only by its user.
///   Accepted only from this machine.
/// - `token:<token>`: a paired device's token.
/// - `code:<code>:<token>`: a pairing code from a link, redeemed for this device's new token.
///   The device makes the token, so a retry after a lost answer presents the same pair and is
///   admitted as the same device.
/// - `ask:<token>`: no code; register `token` as pending until a person approves it.
#[derive(Clone, PartialEq, Eq)]
pub enum Credential {
    Local(String),
    Token(String),
    Code { code: String, token: String },
    Ask(String),
}

/// Longest secret part a credential may carry; real ones are 26 or 52 characters.
pub const MAX_SECRET: usize = 128;

impl Credential {
    /// Reads `Hello.auth`. Says what's wrong without echoing a secret back.
    pub fn parse(auth: &str) -> Result<Self, String> {
        fn secret(part: &str) -> Result<String, String> {
            if part.is_empty() || part.len() > MAX_SECRET || !part.bytes().all(|b| b.is_ascii_alphanumeric())
            {
                Err("the credential is malformed".into())
            } else {
                Ok(part.to_owned())
            }
        }
        let (kind, rest) = auth
            .split_once(':')
            .ok_or_else(|| "the credential has no kind; expected local:, token:, code: or ask:".to_owned())?;
        match kind {
            "local" => Ok(Credential::Local(secret(rest)?)),
            "token" => Ok(Credential::Token(secret(rest)?)),
            "ask" => Ok(Credential::Ask(secret(rest)?)),
            "code" => {
                let (code, token) = rest
                    .split_once(':')
                    .ok_or_else(|| "a code credential is code:<code>:<token>".to_owned())?;
                Ok(Credential::Code {
                    code: secret(code)?,
                    token: secret(token)?,
                })
            }
            _ => Err("unknown credential kind; expected local:, token:, code: or ask:".into()),
        }
    }

    /// As `Hello.auth`.
    pub fn to_auth(&self) -> String {
        match self {
            Credential::Local(token) => format!("local:{token}"),
            Credential::Token(token) => format!("token:{token}"),
            Credential::Code { code, token } => format!("code:{code}:{token}"),
            Credential::Ask(token) => format!("ask:{token}"),
        }
    }
}

/// Credentials are secrets: debug output names only the kind.
impl std::fmt::Debug for Credential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kind = match self {
            Credential::Local(_) => "Local",
            Credential::Token(_) => "Token",
            Credential::Code { .. } => "Code",
            Credential::Ask(_) => "Ask",
        };
        write!(f, "Credential::{kind}(..)")
    }
}

// Fleet UI

/// The longest name a person may give a machine, in characters.
pub const MAX_LABEL: usize = 64;

/// Reads a name a person gave a machine: trimmed, 1 to [`MAX_LABEL`] printable characters, or
/// `None` for an empty one (back to the machine's own name).
pub fn label_of(name: &str) -> Result<Option<String>, String> {
    let name = name.trim();
    if name.is_empty() {
        return Ok(None);
    }
    if name.chars().count() > MAX_LABEL {
        return Err(format!("a machine's name is at most {MAX_LABEL} characters"));
    }
    if name.chars().any(char::is_control) {
        return Err("a machine's name can't hold control characters".into());
    }
    Ok(Some(name.to_owned()))
}

/// How a machine's agent backend is doing, as its satellite last saw it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendHealth {
    /// The backend's id, such as `opencode`.
    pub id: String,
    /// Its version, once it answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Whether it answered its last probe.
    pub healthy: bool,
    /// Why not, when it didn't.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    // Self-update (U6)
    /// The versions of it this machine may install (`update.opencode`), newest last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub supported: Vec<String>,
}

/// How many load samples a fleet snapshot carries for each machine: one per
/// [`HISTORY_STEP_SECS`], the last hour.
pub const HISTORY_LEN: usize = 24;
/// How long one load sample covers.
pub const HISTORY_STEP_SECS: u64 = 150;

/// One machine as the Machines screen shows it: the registry's record with what the commander
/// knows about it beside the log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FleetMachine {
    pub machine: Machine,
    /// The most runs going at once in each of the last [`HISTORY_LEN`] steps, oldest first.
    /// Shorter when the commander has heard from it for less than an hour.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<BackendHealth>,
    /// Its loadout: the revision it runs against the one it should.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<crate::config::MachineState>,
    // Build hosts and device mirrors (F1)
    /// What it offers the fleet: roles, labels, how full it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<crate::fleet::Host>,
}

/// Everything the Machines screen shows, as [`crate::StreamItem::Fleet`]. Small (a fleet is a
/// handful of machines and devices), so each change sends it whole: there is no cursor to
/// resume, and a resubscribe starts with the current one.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Fleet {
    /// The commander's name.
    pub commander: String,
    /// `ftll up`'s own satellite: new things go here by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<MachineId>,
    pub machines: Vec<FleetMachine>,
    /// The subscribing app's device, even without admin scope. Local owners have no device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub you: Option<DeviceId>,
    /// Paired and pending devices; only for an `admin` client, empty otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<Device>,
    /// Whether this client may pair, approve, revoke and rename.
    #[serde(default)]
    pub admin: bool,
    // SSH bootstrap (P2)
    /// Adds over SSH, running and lately finished, newest last; only for an `admin` client.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ssh: Vec<SshJob>,
    // Thread transfer (H9)
    /// Each thread's latest move that is going, or ended within [`crate::transfer::SHOWN_FOR`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moves: Vec<crate::transfer::Move>,
    // Self-update (U6)
    /// What the commander announces, its build included: a machine announcing another can be
    /// updated to it (`update.machine`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub software: Option<String>,
    // Builds (F2)
    /// Builds across the fleet: every one queued or running and the newest done ones.
    #[serde(default, skip_serializing_if = "crate::fleet::Activity::is_empty")]
    pub activity: crate::fleet::Activity,
    // Boat machines (V1)
    /// Boat's connection and the machines rented from it; only for an `admin` client.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rent: Option<crate::provision::Rent>,
}

impl Fleet {
    pub fn machine(&self, id: &MachineId) -> Option<&FleetMachine> {
        self.machines.iter().find(|m| &m.machine.id == id)
    }

    // Thread transfer (H9)
    /// `thread`'s latest move, if one is going or ended lately.
    pub fn move_of(&self, thread: &crate::ThreadId) -> Option<&crate::transfer::Move> {
        self.moves.iter().find(|m| &m.thread == thread)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uplink_requests_use_dotted_names() {
        let register = Uplink::Register(Registration {
            machine: "studio".into(),
            log: "log_1".into(),
            os: "macos".into(),
            arch: "aarch64".into(),
            software: "ftll 0.1.0".into(),
            load: Load {
                running_runs: 2,
                running_threads: 2,
            },
            backend: None,
            labels: Vec::new(),
            fleet: None,
        });
        let json = serde_json::to_string(&register).unwrap();
        assert_eq!(
            json,
            r#"{"uplink":"machine.register","machine":"studio","log":"log_1","os":"macos","arch":"aarch64","software":"ftll 0.1.0","load":{"running_runs":2,"running_threads":2}}"#
        );
        assert_eq!(serde_json::from_str::<Uplink>(&json).unwrap(), register);
        let load = serde_json::to_string(&UplinkNotice::Load(Load {
            running_runs: 1,
            running_threads: 1,
        }))
        .unwrap();
        assert_eq!(
            load,
            r#"{"notice":"machine.load","running_runs":1,"running_threads":1}"#
        );
    }

    #[test]
    fn subject_commands_and_events_sit_flat_beside_the_machine_ones() {
        let list = crate::Command::Machine(Command::List);
        let json = serde_json::to_string(&list).unwrap();
        assert_eq!(json, r#"{"command":"machine.list"}"#);
        assert_eq!(serde_json::from_str::<crate::Command>(&json).unwrap(), list);
        assert!(!list.is_machine_command());

        // The variants before the subjects still win their own names.
        let add: crate::Command = serde_json::from_str(r#"{"command":"project.add","path":"/a"}"#).unwrap();
        assert_eq!(add, crate::Command::ProjectAdd { path: "/a".into() });
        assert!(add.is_machine_command());
        assert!(serde_json::from_str::<crate::Command>(r#"{"command":"hub.nothing"}"#).is_err());

        let offline = crate::Event::Machine(Event::Offline {
            machine: "studio".into(),
            last_seen: 5,
        });
        let record = crate::EventRecord {
            seq: crate::Seq(3),
            at: 6,
            event: offline.clone(),
        };
        let json = serde_json::to_string(&record).unwrap();
        assert_eq!(
            json,
            r#"{"seq":3,"at":6,"event":"machine.offline","machine":"studio","last_seen":5}"#
        );
        assert_eq!(serde_json::from_str::<crate::EventRecord>(&json).unwrap(), record);
        assert!(offline.is_commander_event() && !offline.in_shell() && offline.thread().is_none());
    }

    // Trust
    #[test]
    fn device_commands_use_dotted_names_and_skip_defaults() {
        let pair = crate::Command::Machine(Command::DevicePair {
            role: Role::Client,
            scopes: vec![Scope::Read],
            ttl_secs: None,
            host: None,
            transport: None,
            fleet: None,
        });
        let json = serde_json::to_string(&pair).unwrap();
        assert_eq!(
            json,
            r#"{"command":"device.pair","role":"client","scopes":["read"]}"#
        );
        assert_eq!(serde_json::from_str::<crate::Command>(&json).unwrap(), pair);
        let revoke: crate::Command =
            serde_json::from_str(r#"{"command":"device.revoke","device":"dev_a"}"#).unwrap();
        assert_eq!(
            revoke,
            crate::Command::Machine(Command::DeviceRevoke {
                device: "dev_a".into()
            })
        );
        let approve: crate::Command =
            serde_json::from_str(r#"{"command":"device.approve","device":"dev_b"}"#).unwrap();
        assert_eq!(
            approve,
            crate::Command::Machine(Command::DeviceApprove {
                device: "dev_b".into(),
                scopes: None
            })
        );
        assert!(!approve.is_machine_command());
    }

    #[test]
    fn credentials_round_trip_and_hide_their_secrets() {
        for credential in [
            Credential::Local("abc".into()),
            Credential::Token("def".into()),
            Credential::Code {
                code: "ghi".into(),
                token: "jkl".into(),
            },
            Credential::Ask("mno".into()),
        ] {
            let auth = credential.to_auth();
            assert_eq!(Credential::parse(&auth), Ok(credential.clone()));
            let debug = format!("{credential:?}");
            assert!(
                !["abc", "def", "ghi", "jkl", "mno"]
                    .iter()
                    .any(|s| debug.contains(s)),
                "{debug}"
            );
        }
        for bad in [
            "",
            "token",
            "token:",
            "code:abc",
            "code::abc",
            "secret:abc",
            "token:a b",
            "token:a:b",
            "ask:é",
        ] {
            let error = Credential::parse(bad).unwrap_err();
            assert!(!error.is_empty(), "{bad:?}");
        }
        assert!(Credential::parse(&format!("token:{}", "a".repeat(MAX_SECRET + 1))).is_err());
        assert_eq!(Scope::parse("operate"), Some(Scope::Operate));
        assert_eq!(Scope::parse("root"), None);
    }
}
