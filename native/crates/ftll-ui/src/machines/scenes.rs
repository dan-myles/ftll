//! The Machines screen's scenes: a fleet of three (home, one busy on n0's relay with its loadout
//! pending, one offline) and a machine asking to join, then each dialog, the new-thread picker,
//! and a thread whose machine is offline.

use ftll_client::{Topic, Update};
use ftll_protocol::config::{Kind, MachineState, Rev};
use ftll_protocol::link::Role;
use ftll_protocol::machine::{
    BackendHealth, Device, DeviceStatus, Fleet, FleetMachine, Load, Machine, MachineStatus, Pairing, Route,
    Scope, SshFailure, SshJob, SshLine, SshProblem, SshStep, StepState, Transfer,
};
use ftll_protocol::placement::Checkout;
use ftll_protocol::{Reply, StreamItem};

use crate::app::State;
use crate::scenes::{EXAMPLE_HOST, SCENE_EPOCH};

const NOW: i64 = SCENE_EPOCH + 4 * 3_600_000;

pub(crate) fn machine(
    id: &str,
    os: &str,
    arch: &str,
    online: bool,
    route: Option<Route>,
    runs: u32,
) -> Machine {
    Machine {
        id: id.into(),
        name: id.into(),
        os: os.into(),
        arch: arch.into(),
        software: "ftll 0.1.0".into(),
        log: format!("log_{id}").as_str().into(),
        status: if online {
            MachineStatus::Online
        } else {
            MachineStatus::Offline
        },
        last_mirrored: None,
        last_seen: if online {
            NOW
        } else {
            NOW - 2 * 3_600_000 - 20 * 60_000
        },
        load: online.then_some(Load {
            running_runs: runs,
            running_threads: runs,
        }),
        route,
        label: None,
        diverged: None,
    }
}

fn config(id: &str, online: bool, applied: u64) -> MachineState {
    MachineState {
        machine: id.into(),
        online,
        wanted: Rev(7),
        wanted_hash: "h7".into(),
        applied: Some(Rev(applied)),
        applied_hash: Some(format!("h{applied}")),
        applied_at: Some(NOW - 600_000),
        took: None,
        deadbolt: None,
        in_sync: applied == 7,
        error: None,
        error_at: None,
        items: [(Kind::Mcp, 3), (Kind::Skill, 2)].into_iter().collect(),
    }
}

pub(crate) fn opencode() -> Option<BackendHealth> {
    Some(BackendHealth {
        id: "opencode".into(),
        version: Some("2.4.6".into()),
        healthy: true,
        error: None,
        supported: vec!["2.4.6".into()],
    })
}

fn device(id: &str, name: &str, role: Role, status: DeviceStatus) -> Device {
    Device {
        id: id.into(),
        name: name.into(),
        role,
        scopes: match role {
            Role::Client => vec![Scope::Read, Scope::Operate],
            _ => Vec::new(),
        },
        status,
        created: NOW - 86_400_000,
        last_seen: Some(NOW - 5 * 60_000),
        phrase: (status == DeviceStatus::Pending).then(|| "cedar banjo atlas cliff amber cloud".into()),
        links: u32::from(status == DeviceStatus::Active && role == Role::Client),
        endpoint: None,
    }
}

// Fleet roles (F1)
/// A scene machine's kind, for a host with realistic roles, labels and capabilities.
#[derive(Debug, Clone, Copy)]
pub(crate) enum HostKind {
    /// A Mac with Xcode that runs threads.
    MacThreads,
    /// A Linux x86_64 build and simulator machine with the Android SDK.
    LinuxBuild,
    /// A Linux arm64 board that runs threads: no devices, no 3D.
    LinuxArm,
    /// A Boat VM: Linux x86_64, builds, no Android SDK.
    Boat,
}

/// What a machine of `kind` offers, as the commander would say it.
pub(crate) fn host(kind: HostKind) -> ftll_protocol::fleet::Host {
    use ftll_protocol::fleet::{CapState, Capability, Host, Label, Roles};
    let cap = |key: &str, state: CapState, reason: Option<&str>, version: Option<&str>| Capability {
        key: key.into(),
        state,
        reason: reason.map(Into::into),
        version: version.map(Into::into),
    };
    let label = |key: &str, value: &str| Label::detected(key, Some(value));
    use CapState::{Available, Off, Unavailable};
    let no_android = Some("Android emulators need the Android SDK");
    let no_xcode = Some("Xcode builds need macOS");
    let no_ios = Some("iOS simulators need macOS with Xcode");
    let no_devices = Some("Devices need Xcode on macOS or the Android SDK");
    match kind {
        HostKind::MacThreads => Host {
            roles: Roles {
                three_d: true,
                three_d_slots: 2,
                ..Roles::default()
            },
            labels: vec![
                label("arch", "arm64"),
                label("baku", "0.6.1"),
                label("os", "macos"),
                label("xcode", "16.4"),
            ],
            capabilities: vec![
                cap("threads", Available, None, None),
                cap("builds", Off, None, None),
                cap("xcode", Off, None, None),
                cap("devices", Off, None, None),
                cap("ios", Off, None, None),
                cap("android", Unavailable, no_android, None),
                cap("3d", Available, None, None),
                cap("baku", Available, None, Some("0.6.1")),
                cap("simlock", Off, None, None),
            ],
            ..Host::default()
        },
        HostKind::LinuxBuild => Host {
            roles: Roles {
                threads: false,
                build: true,
                build_slots: 4,
                devices: true,
                ..Roles::default()
            },
            labels: vec![
                label("android-sdk", "35"),
                label("arch", "x86_64"),
                label("os", "linux"),
                label("simlock", "0.11.0"),
            ],
            builds_running: 1,
            device_capacity: 6,
            capabilities: vec![
                cap("threads", Off, None, None),
                cap("builds", Available, None, None),
                cap("xcode", Unavailable, no_xcode, None),
                cap("devices", Available, None, None),
                cap("ios", Unavailable, no_ios, None),
                cap("android", Available, None, None),
                cap("3d", Off, None, None),
                cap("baku", Off, None, None),
                cap("simlock", Available, None, Some("0.11.0")),
            ],
            ..Host::default()
        },
        HostKind::LinuxArm => Host {
            labels: vec![label("arch", "arm64"), label("os", "linux")],
            capabilities: vec![
                cap("threads", Available, None, None),
                cap("builds", Off, None, None),
                cap("xcode", Unavailable, no_xcode, None),
                cap("devices", Unavailable, no_devices, None),
                cap("ios", Unavailable, no_ios, None),
                cap("android", Unavailable, no_android, None),
                cap(
                    "3d",
                    Unavailable,
                    Some("3D needs macOS (Apple silicon) or Linux x86_64"),
                    None,
                ),
                cap(
                    "baku",
                    Unavailable,
                    Some("Baku needs macOS (Apple silicon) or Linux x86_64"),
                    None,
                ),
                cap("simlock", Off, None, None),
            ],
            ..Host::default()
        },
        HostKind::Boat => Host {
            roles: Roles {
                threads: false,
                build: true,
                build_slots: 2,
                ..Roles::default()
            },
            labels: vec![
                label("arch", "x86_64"),
                label("os", "linux"),
                label("provider", "boat"),
            ],
            capabilities: vec![
                cap("threads", Off, None, None),
                cap("builds", Available, None, None),
                cap("xcode", Unavailable, no_xcode, None),
                cap("devices", Unavailable, no_devices, None),
                cap("ios", Unavailable, no_ios, None),
                cap("android", Unavailable, no_android, None),
                cap("3d", Off, None, None),
                cap("baku", Off, None, None),
                cap("simlock", Off, None, None),
            ],
            ..Host::default()
        },
    }
}

/// The fleet every Machines scene starts from.
pub fn fleet() -> Fleet {
    Fleet {
        commander: EXAMPLE_HOST.into(),
        home: Some("this-mac".into()),
        machines: vec![
            FleetMachine {
                machine: Machine {
                    name: EXAMPLE_HOST.into(),
                    ..machine("this-mac", "macos", "aarch64", true, Some(Route::Local), 1)
                },
                history: vec![
                    0, 1, 1, 2, 1, 0, 0, 1, 2, 3, 2, 1, 1, 0, 0, 0, 1, 1, 2, 2, 1, 1, 0, 1,
                ],
                backend: opencode(),
                config: Some(config("this-mac", true, 7)),
                host: Some(host(HostKind::MacThreads)),
            },
            FleetMachine {
                machine: machine(
                    "studio",
                    "linux",
                    "x86_64",
                    true,
                    Some(Route::RelayedCommander),
                    3,
                ),
                history: vec![
                    1, 2, 3, 4, 4, 3, 4, 4, 2, 3, 4, 4, 3, 3, 4, 4, 4, 3, 2, 3, 4, 4, 3, 3,
                ],
                backend: opencode(),
                config: Some(config("studio", true, 6)),
                host: Some(host(HostKind::LinuxBuild)),
            },
            FleetMachine {
                machine: machine("pi", "linux", "aarch64", false, None, 0),
                history: Vec::new(),
                backend: None,
                config: Some(config("pi", false, 6)),
                host: Some(host(HostKind::LinuxArm)),
            },
        ],
        devices: vec![
            device("dev_build", "build-box", Role::Satellite, DeviceStatus::Pending),
            device("dev_studio", "studio", Role::Satellite, DeviceStatus::Active),
            device("dev_pi", "pi", Role::Satellite, DeviceStatus::Active),
            device("dev_laptop", "laptop", Role::Client, DeviceStatus::Active),
        ],
        admin: true,
        ssh: Vec::new(),
        ..Fleet::default()
    }
}

pub(crate) fn with_fleet(s: &mut State, fleet: Fleet) {
    s.apply(Update::Stream {
        topic: Topic::Fleet,
        item: StreamItem::Fleet(Box::new(fleet)),
    });
}

/// The projects scene, its website project held on all three machines and one thread on `pi`.
pub(crate) fn fleet_projects(s: &mut State) {
    crate::scenes::projects(s);
    with_fleet(s, fleet());
    for project in &mut s.store.shell.projects {
        if project.id.as_str() == "p-site" {
            project.git = Some(true);
            project.remote = Some("https://github.com/acme/website.git".into());
            project.repo = project
                .remote
                .as_deref()
                .and_then(ftll_protocol::repos::RepoKey::parse);
            project.checkouts = ["this-mac", "studio", "pi"]
                .into_iter()
                .map(|m| Checkout {
                    machine: m.into(),
                    path: "/Users/you/src/website".into(),
                })
                .collect();
        }
    }
    for thread in &mut s.store.shell.threads {
        thread.machine = Some(
            if thread.id.as_str() == "t-copy" {
                "pi"
            } else {
                "this-mac"
            }
            .into(),
        );
    }
}

pub fn satellite(s: &mut State) {
    screen(s);
    let fleet = s.store.fleet.as_mut().unwrap();
    let studio = fleet
        .machines
        .iter_mut()
        .find(|m| m.machine.id.as_str() == "studio")
        .unwrap();
    studio.machine.last_mirrored = Some(NOW - 8_000);
    s.machines.page = super::overview::Page::Satellite(studio.machine.id.clone());
}

pub fn screen(s: &mut State) {
    fleet_projects(s);
    s.open_machines();
    s.machines.page = super::overview::Page::Controls;
    s.fleet.tab = crate::fleet::Tab::Machines;
}

/// O2: Machines on a MacBook that is a client of the Construct on Iris, which is its own
/// satellite: one machine, the commander's own, running threads.
pub fn client(s: &mut State) {
    screen(s);
    let mut fleet = fleet();
    fleet
        .machines
        .retain(|m| Some(&m.machine.id) == fleet.home.as_ref());
    let mut laptop = device("dev_laptop", "laptop", Role::Client, DeviceStatus::Active);
    laptop.scopes.push(Scope::Admin);
    fleet.you = Some(laptop.id.clone());
    fleet.devices = vec![
        laptop,
        device("dev_tablet", "tablet", Role::Client, DeviceStatus::Active),
    ];
    with_fleet(s, fleet);
    s.machines.connector = Some(std::sync::Arc::new(ClientOf(EXAMPLE_HOST.into())));
}

/// A connector paired with a commander on another machine.
pub(crate) struct ClientOf(pub String);

impl super::Connector for ClientOf {
    fn join(&self, _: String, _: u64) {}
    fn go_local(&self) {}
    fn remote(&self) -> Option<String> {
        Some(self.0.clone())
    }
    fn remote_key(&self) -> Option<String> {
        Some("8f3c2a91d4".into())
    }
    fn commander(&self) {}
    fn browse(&self, _: bool) {}
    fn ask(&self, _: ftll_client::Nearby, _: u64) {}
    fn stop_ask(&self) {}
    fn keep_running(&self) {}
    fn survey(&self) {}
    fn remove_from_mac(&self, _: ftll_client::this_mac::Footprint, _: ftll_client::this_mac::Removal) {}
    fn become_client(&self, _: ftll_client::this_mac::Footprint) {}

    fn disconnect(&self) {}
}

// Self-update (U6)
/// The commander on a new build, this Mac on it too, studio and pi still on the last one.
pub fn update(s: &mut State) {
    screen(s);
    let mut fleet = fleet();
    fleet.software = Some("ftll 0.1.0 (build 4f2a9c1e7b03)".into());
    for m in &mut fleet.machines {
        // Studio's OpenCode is one FTLL doesn't speak.
        if m.machine.name == "studio"
            && let Some(backend) = &mut m.backend
        {
            backend.version = Some("2.5.0".into());
        }
        m.machine.software = if Some(&m.machine.id) == fleet.home.as_ref() {
            "ftll 0.1.0 (build 4f2a9c1e7b03)".into()
        } else {
            "ftll 0.1.0 (build 91d0e6a2c5f8)".into()
        };
    }
    with_fleet(s, fleet);
}

pub fn versions(s: &mut State) {
    update(s);
    let fleet = s.store.fleet.as_mut().unwrap();
    let mut forge = fleet.machines[1].clone();
    forge.machine.id = "forge".into();
    forge.machine.name = "forge".into();
    fleet.machines.push(forge);
    s.machines.page = super::overview::Page::Updates;
}

pub fn pair(s: &mut State) {
    screen(s);
    s.machines.pair = Some(super::Pair {
        view: super::dialogs::PairView::Code,
        preset: 0,
        duties: ftll_protocol::fleet::PRESETS[0].1.to_vec(),
        role: Role::Satellite,
        request: Some("r-pair".into()),
        pairing: None,
        error: None,
    });
    s.machines.asked.insert("r-pair".into(), super::Asked::Pair);
    s.apply(Update::Replied {
        request: "r-pair".into(),
        reply: Reply::Pairing {
            pairing: Pairing {
                link: "ftll://5f0c2a9e4b1d7c3e8a6f2b0d9c4e1a7b3f8d2c6e0a9b4f1d7e3c8a2b6f0d9e4c?relay=n0&addr=192.168.1.20%3A7420#k3v9q2mxw7trp4hn"
                    .into(),
                role: Role::Satellite,
                scopes: Vec::new(),
                expires: NOW + 15 * 60_000,
                fingerprint: String::new(),
                warning: None,
            },
        },
    });
}

pub fn pair_link(s: &mut State) {
    pair(s);
    s.machines.pair.as_mut().unwrap().view = super::dialogs::PairView::Link;
    s.show_fleet_overview();
}

pub fn approve(s: &mut State) {
    screen(s);
    s.review("dev_build".into());
}

pub fn connect_link(s: &mut State) {
    screen(s);
    s.open_connect();
}

pub fn connect(s: &mut State) {
    connect_link(s);
    if let Some(connect) = &mut s.machines.connect {
        connect.link = rune::TextEdit::new("ftll://10.0.0.2:7420").secure();
    }
    s.connect();
}

// Roles (O2)
pub(crate) fn found(s: &mut State) {
    for (seed, name, system, addr) in [
        (3, EXAMPLE_HOST, "macos", "192.168.1.20:7421"),
        (9, "forge", "linux", "192.168.1.31:7421"),
    ] {
        let nearby = ftll_client::Nearby::sample(seed, name, system, addr.parse().unwrap());
        s.nearby_seen(ftll_client::Seen::Found(nearby));
    }
}

/// The connect dialog on a fresh Mac: two commanders on the LAN, and the link field.
pub fn connect_nearby(s: &mut State) {
    connect_link(s);
    found(s);
    for (n, ms) in s.machines.connect.as_mut().unwrap().nearby.iter_mut().zip([4, 9]) {
        n.discovery_time = Some(std::time::Duration::from_millis(ms));
    }
}

/// Asked Iris to join: the six words to compare on it.
pub fn connect_asking(s: &mut State) {
    connect_nearby(s);
    s.machines.connector = Some(std::sync::Arc::new(Quiet));
    s.ask_nearby(0);
    let attempt = s
        .machines
        .connect
        .as_ref()
        .and_then(|c| c.busy)
        .unwrap_or_default();
    s.asked_phrase(attempt, "copper lantern orbit velvet harbor quiet".into());
}

/// A connector that does nothing, for a scene that shows an ask under way.
pub(crate) struct Quiet;

impl super::Connector for Quiet {
    fn join(&self, _: String, _: u64) {}
    fn go_local(&self) {}
    fn remote(&self) -> Option<String> {
        None
    }
    fn commander(&self) {}
    fn browse(&self, _: bool) {}
    fn ask(&self, _: ftll_client::Nearby, _: u64) {}
    fn stop_ask(&self) {}

    fn keep_running(&self) {}

    fn survey(&self) {}

    fn remove_from_mac(&self, _: ftll_client::this_mac::Footprint, _: ftll_client::this_mac::Removal) {}

    fn become_client(&self, _: ftll_client::this_mac::Footprint) {}

    fn disconnect(&self) {}

    fn remote_key(&self) -> Option<String> {
        None
    }
}

/// S5: a machine restored from an older backup: what it said, and Mirror again; then its
/// confirmation.
pub fn diverged(s: &mut State) {
    screen(s);
    if let Some(fleet) = s.store.fleet.as_mut()
        && let Some(studio) = fleet
            .machines
            .iter_mut()
            .find(|m| m.machine.id.as_str() == "studio")
    {
        studio.machine.diverged = Some(ftll_protocol::machine::Diverged {
            mirrored: ftll_protocol::Seq(4_812),
            reason: "its log is at event 3,960, behind the 4,812 mirrored here".into(),
        });
    }
}

pub fn remirror(s: &mut State) {
    diverged(s);
    s.machines.action = Some(super::actions::Action::Remirror("studio".into()));
}

pub fn rename(s: &mut State) {
    screen(s);
    s.machines.action = Some(super::actions::Action::Rename(
        "studio".into(),
        Box::new(rune::TextEdit::new("Design studio")),
    ));
}

pub fn actions(s: &mut State) {
    diverged(s);
    s.machines.action = Some(super::actions::Action::Menu("studio".into()));
}

pub fn threads(s: &mut State) {
    screen(s);
    s.machines.action = Some(super::actions::Action::Threads("this-mac".into()));
}

/// Studio runs threads too, but has no copy of the website yet.
fn website(s: &mut State) {
    fleet_projects(s);
    if let Some(studio) = s.store.fleet.as_mut().and_then(|fleet| {
        fleet
            .machines
            .iter_mut()
            .find(|m| m.machine.id.as_str() == "studio")
    }) {
        let host = studio.host.as_mut().unwrap();
        host.roles.threads = true;
        if let Some(cap) = host.capabilities.iter_mut().find(|cap| cap.key == "threads") {
            cap.state = ftll_protocol::fleet::CapState::Available;
        }
    }
    for p in &mut s.store.shell.projects {
        p.checkouts.retain(|c| c.machine.as_str() != "studio");
    }
}

pub fn preparing(s: &mut State) {
    picker(s);
    s.outbox = Some(std::sync::Arc::new(crate::scenes::motion::Asked::default()));
    s.place_picked();
    s.open_machines();
    s.machines.page = super::overview::Page::Controls;
    s.fleet.tab = crate::fleet::Tab::Machines;
}

pub fn picker(s: &mut State) {
    website(s);
    s.machines.places.insert(
        "p-site".into(),
        ftll_protocol::placement::Place::Machine {
            machine: "studio".into(),
        },
    );
    s.pick_machine(&"p-site".into());
}

// Host picker (U6)
/// A new, empty thread in the website project, its machine menu open.
pub fn host_picker(s: &mut State) {
    website(s);
    let mut thread =
        crate::scenes::thread("t-new", "p-site", "New thread", ftll_protocol::ThreadStatus::Idle);
    thread.machine = Some("this-mac".into());
    s.store.shell.threads.push(thread.clone());
    s.apply(Update::Stream {
        topic: Topic::Thread("t-new".into()),
        item: StreamItem::Thread(ftll_protocol::ThreadSnapshot {
            seq: ftll_protocol::Seq(1),
            thread,
            runs: Vec::new(),
            items: Vec::new(),
            log: None,
            queue: Vec::new(),
            usage: None,
            session_from: None,
            undelivered: Vec::new(),
        }),
    });
    s.selected = Some("t-new".into());
    s.machines.host_menu = true;
}

/// A thread on `pi`, which is offline, with a message typed.
pub fn offline_thread(s: &mut State) {
    crate::offline::scene(s);
    with_fleet(s, fleet());
    for project in &mut s.store.shell.projects {
        if project.id.as_str() == "p-ftll" {
            project.checkouts = ["this-mac", "pi"]
                .into_iter()
                .map(|machine| Checkout {
                    machine: machine.into(),
                    path: "/Users/you/src/ftll".into(),
                })
                .collect();
        }
    }
    for thread in &mut s.store.shell.threads {
        thread.machine = Some(
            if thread.id.as_str() == "t-sqlite" {
                "pi"
            } else {
                "this-mac"
            }
            .into(),
        );
    }
    s.offline.unsent = None;
    s.store.last_error = None;
    s.composer.set_draft("Ship it once you're back");
}

// SSH bootstrap (P2)

/// The add-over-SSH sheet with a target typed.
pub fn ssh_form(s: &mut State) {
    screen(s);
    s.show_fleet_overview();
    s.open_ssh();
    if let Some(sheet) = &mut s.machines.ssh {
        sheet.target = rune::TextEdit::new("dan@forge.lan");
    }
}

fn ssh_job(steps: &[(SshStep, StepState, &str)], failure: Option<SshFailure>) -> SshJob {
    SshJob {
        target: "dan@forge.lan".into(),
        install: false,
        no_copy: false,
        steps: steps
            .iter()
            .map(|(step, state, text)| SshLine {
                step: *step,
                state: *state,
                text: (*text).into(),
                // Copying: 17 of 41 MB.
                transfer: (*step == SshStep::Copy && *state == StepState::Running).then_some(Transfer {
                    sent: 17 * 1024 * 1024,
                    total: 41 * 1024 * 1024,
                }),
            })
            .collect(),
        machine: Some("forge".into()),
        done: failure.is_some() || steps.iter().all(|(_, state, _)| *state == StepState::Done),
        failure,
        started: NOW - 20_000,
    }
}

fn ssh_asked(s: &mut State, job: SshJob) {
    ssh_form(s);
    if let Some(sheet) = &mut s.machines.ssh {
        sheet.install = false;
        sheet.asked = Some(job.target.clone());
    }
    let mut fleet = fleet();
    if job.done && job.failure.is_none() {
        fleet.machines.push(FleetMachine {
            machine: machine("forge", "linux", "x86_64", true, Some(Route::Ssh), 0),
            history: Vec::new(),
            backend: opencode(),
            config: None,
            host: Some(host(HostKind::LinuxBuild)),
        });
    }
    fleet.ssh = vec![job];
    with_fleet(s, fleet);
}

/// Copying `ftll` over, two steps done.
pub fn ssh_progress(s: &mut State) {
    ssh_asked(
        s,
        ssh_job(
            &[
                (
                    SshStep::Reach,
                    StepState::Done,
                    "Reached forge.lan, which runs Linux x86_64",
                ),
                (
                    SshStep::Copy,
                    StepState::Running,
                    "Copying ftll 0.1.0 for Linux x86_64 to forge (41 MB)",
                ),
            ],
            None,
        ),
    );
}

/// The login refused, with what `ssh` said.
pub fn ssh_failed(s: &mut State) {
    ssh_asked(
        s,
        ssh_job(
            &[(SshStep::Reach, StepState::Failed, "Reaching dan@forge.lan")],
            Some(SshFailure {
                problem: SshProblem::AuthRefused,
                message: "forge.lan refused the login.".into(),
                fix: "FTLL signs in with your SSH keys and agent, never a password. In a terminal, the first command should sign in without asking for one; if it asks, the second adds your key:".into(),
                run: vec!["ssh dan@forge.lan".into(), "ssh-copy-id dan@forge.lan".into()],
                said: Some("dan@forge.lan: Permission denied (publickey,password,keyboard-interactive).".into()),
            }),
        ),
    );
}

/// Every step done: the machine joined.
pub fn ssh_joined(s: &mut State) {
    ssh_asked(
        s,
        ssh_job(
            &[
                (
                    SshStep::Reach,
                    StepState::Done,
                    "Reached forge.lan, which runs Linux x86_64",
                ),
                (
                    SshStep::Copy,
                    StepState::Done,
                    "Copied ftll 0.1.0 for Linux x86_64 to forge (41 MB)",
                ),
                (
                    SshStep::Link,
                    StepState::Done,
                    "Started ftll satellite on forge over SSH",
                ),
                (SshStep::Online, StepState::Done, "forge joined the fleet"),
            ],
            None,
        ),
    );
    use ftll_protocol::flows::{Flows, LinkFlow, Peer};
    s.apply(Update::Stream {
        topic: Topic::Flows,
        item: StreamItem::Flows(Box::new(Flows {
            at: NOW,
            links: vec![LinkFlow {
                peer: Peer::Machine("forge".into()),
                route: Some(Route::Ssh),
                rtt_ms: Some(6),
                rates: Vec::new(),
            }],
        })),
    });
}
