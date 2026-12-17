//! Build hosts and device mirrors in snapshots: the Machines fleet with this Mac as a build and
//! device host and `studio` (Linux) building and hosting an Android emulator; builds running,
//! queued and done; two leased devices; and a thread with its device open.
//!
//! [`frame`] draws a stand-in for a decoded screen frame: an app's screen as the device shows it,
//! in the app's own colours, not FTLL's.

use ftll_protocol::fleet::{
    Artifact, Build, BuildState, CapState, Capability, Host, Label, Lease, Platform, Roles,
};
use ftll_protocol::lane::BlobId;

use super::Tab;
use super::mirror::Picture;
use crate::app::State;
use crate::scenes::SCENE_EPOCH;

const NOW: i64 = SCENE_EPOCH + 4 * 3_600_000;
const MIN: i64 = 60_000;

fn labels(list: &[(&str, Option<&str>, bool)]) -> Vec<Label> {
    list.iter()
        .map(|&(k, v, detected)| {
            if detected {
                Label::detected(k, v)
            } else {
                Label::new(k, v)
            }
        })
        .collect()
}

fn blob(n: u8) -> BlobId {
    BlobId::parse(&format!("{n:02x}").repeat(32)).expect("hex")
}

fn build(
    id: &str,
    thread: &str,
    host: &str,
    command: &str,
    state: BuildState,
    start: i64,
    end: Option<i64>,
) -> Build {
    Build {
        id: id.into(),
        thread: thread.into(),
        host: (state != BuildState::Queued).then(|| host.into()),
        command: command.into(),
        target: None,
        progress: None,
        labels: Vec::new(),
        commit: "4f2a9c1e8b7d".into(),
        dirty: true,
        state,
        exit_code: match state {
            BuildState::Succeeded => Some(0),
            BuildState::Failed => Some(65),
            _ => None,
        },
        queued_at: NOW - start - MIN,
        started_at: (state != BuildState::Queued).then_some(NOW - start),
        ended_at: end.map(|e| NOW - e),
        artifacts: Vec::new(),
        log_len: 0,
        project: "ftll".into(),
        error: None,
        cancelling: false,
    }
}

/// The fleet's roles, builds and leases.
pub fn with_fleet(s: &mut State) {
    let mut fleet = crate::machines::scenes::fleet();
    let hosts: Vec<(&str, Host)> = vec![
        (
            "this-mac",
            Host {
                roles: Roles {
                    threads: true,
                    thread_slots: None,
                    build: true,
                    build_slots: 2,
                    devices: true,
                    // Baku (B1)
                    three_d: true,
                    three_d_slots: 2,
                    cordon: false,
                },
                labels: labels(&[
                    ("os", Some("macos"), true),
                    ("arch", Some("arm64"), true),
                    ("xcode", Some("16.4"), true),
                    ("node", Some("22"), true),
                    ("simlock", Some("0.11.0"), true),
                    ("baku", Some("0.6.1"), true),
                    ("gpu", None, true),
                ]),
                builds_running: 1,
                devices_leased: 1,
                device_capacity: 4,
                scenes_open: 1,
                capabilities: caps(&[
                    ("threads", CapState::Available, None, None),
                    ("builds", CapState::Available, None, None),
                    ("xcode", CapState::Available, None, None),
                    ("devices", CapState::Available, None, None),
                    ("ios", CapState::Available, None, None),
                    (
                        "android",
                        CapState::Unavailable,
                        Some("Android emulators need the Android SDK"),
                        None,
                    ),
                    ("3d", CapState::Available, None, None),
                    ("baku", CapState::Available, None, Some("0.6.1")),
                    ("simlock", CapState::Available, None, Some("0.11.0")),
                ]),
                problems: Vec::new(),
            },
        ),
        (
            "studio",
            Host {
                // A build and simulator machine: no threads of its own.
                roles: Roles {
                    threads: false,
                    thread_slots: None,
                    build: true,
                    build_slots: 4,
                    devices: true,
                    three_d: false,
                    three_d_slots: 2,
                    cordon: false,
                },
                labels: labels(&[
                    ("os", Some("linux"), true),
                    ("arch", Some("x86_64"), true),
                    ("android-sdk", Some("35"), true),
                    ("java", Some("21"), true),
                    ("simlock", Some("0.11.0"), true),
                    ("gpu", None, false),
                ]),
                builds_running: 1,
                devices_leased: 1,
                device_capacity: 6,
                scenes_open: 0,
                capabilities: caps(&[
                    ("threads", CapState::Off, None, None),
                    ("builds", CapState::Available, None, None),
                    (
                        "xcode",
                        CapState::Unavailable,
                        Some("Xcode builds need macOS"),
                        None,
                    ),
                    ("devices", CapState::Available, None, None),
                    (
                        "ios",
                        CapState::Unavailable,
                        Some("iOS simulators need macOS with Xcode"),
                        None,
                    ),
                    ("android", CapState::Available, None, None),
                    ("3d", CapState::Off, None, None),
                    ("baku", CapState::Off, None, None),
                    ("simlock", CapState::Available, None, Some("0.11.0")),
                ]),
                problems: Vec::new(),
            },
        ),
    ];
    for m in &mut fleet.machines {
        m.host = Some(Host::default());
        for (id, host) in &hosts {
            if m.machine.id.as_str() == *id {
                m.host = Some(host.clone());
            }
        }
    }
    crate::machines::scenes::with_fleet(s, fleet);
    let mut ios = build(
        "b-ios",
        "t-stream",
        "this-mac",
        "xcodebuild -scheme Trips -destination 'platform=iOS Simulator,name=iPhone 16 Pro' build",
        BuildState::Running,
        2 * MIN + 14_000,
        None,
    );
    ios.target = Some("iOS simulator".into());
    ios.progress = Some(ftll_protocol::fleet::BuildProgress {
        completed: 124,
        total: 138,
    });
    ios.labels = vec!["xcode>=16".to_owned()];
    let mut gradle = build(
        "b-gradle",
        "t-copy",
        "studio",
        "./gradlew :app:assembleDebug",
        BuildState::Running,
        48_000,
        None,
    );
    gradle.target = Some("Android debug".into());
    let queued = build(
        "b-test",
        "t-sqlite",
        "this-mac",
        "cargo test --workspace",
        BuildState::Queued,
        0,
        None,
    );
    let mut done = build(
        "b-done",
        "t-copy",
        "studio",
        "./gradlew :app:assembleRelease",
        BuildState::Succeeded,
        40 * MIN,
        Some(36 * MIN),
    );
    done.target = Some("Android release".into());
    done.artifacts = vec![Artifact {
        path: "app/build/outputs/apk/release/app-release.apk".into(),
        size: 18_400_000,
        blob: blob(1),
        dir: false,
    }];
    let mut failed = build(
        "b-failed",
        "t-stream",
        "this-mac",
        "xcodebuild test -scheme Trips",
        BuildState::Failed,
        62 * MIN,
        Some(58 * MIN),
    );
    failed.target = Some("iOS tests".into());
    // Builds (F2): builds come with the commander's fleet, newest first.
    let mut builds = vec![failed, done, ios, gradle, queued];
    builds.sort_by_key(|b| std::cmp::Reverse(b.queued_at));
    if let Some(fleet) = s.store.fleet.as_mut() {
        fleet.activity.builds = builds;
    }
    // Build hosts and device mirrors (F1): leases come with the commander's fleet too.
    let leases = vec![
        Lease {
            id: "ftll-t-stream-1".into(),
            thread: "t-stream".into(),
            host: "this-mac".into(),
            platform: Platform::Ios,
            model: "iPhone 16 Pro".into(),
            os: "18.4".into(),
            physical: false,
            since: NOW - 12 * MIN,
            expires: NOW + 13 * MIN,
        },
        Lease {
            id: "ftll-t-copy-1".into(),
            thread: "t-copy".into(),
            host: "studio".into(),
            platform: Platform::Android,
            model: "Pixel 9".into(),
            os: "35".into(),
            physical: false,
            since: NOW - 31 * MIN,
            expires: NOW + 9 * MIN,
        },
    ];
    if let Some(fleet) = s.store.fleet.as_mut() {
        fleet.activity.leases = leases;
    }
    s.fleet
        .pictures
        .insert("ftll-t-stream-1".into(), Picture::StandIn(0));
    s.fleet
        .pictures
        .insert("ftll-t-copy-1".into(), Picture::StandIn(1));
    s.fleet.logs.insert(
        "b-ios".into(),
        vec![
            "CompileSwift normal arm64 Trips/TripList.swift".into(),
            "CompileSwift normal arm64 Trips/TripDetail.swift".into(),
            "Ld Trips.app/Trips normal arm64".into(),
        ],
    );
    s.fleet.open_log = Some("b-ios".into());
}

pub fn machines(s: &mut State) {
    crate::machines::scenes::screen(s);
    with_fleet(s);
    // No one waiting to join: the join request has its own scenes.
    if let Some(f) = s.store.fleet.as_mut() {
        f.devices
            .retain(|d| d.status != ftll_protocol::machine::DeviceStatus::Pending);
    }
    s.fleet.tab = Tab::Machines;
}

pub fn builds(s: &mut State) {
    machines(s);
    s.fleet.tab = Tab::Builds;
}

pub fn devices(s: &mut State) {
    devices_preview(s);
    s.fleet.pictures.clear();
}

pub fn devices_preview(s: &mut State) {
    setup_studio(s);
    let fleet = s.store.fleet.as_mut().unwrap();
    for lease in &mut fleet.activity.leases {
        lease.host = "studio".into();
    }
    for machine in &mut fleet.machines {
        if let Some(host) = &mut machine.host {
            host.devices_leased = if machine.machine.id.as_str() == "studio" {
                2
            } else {
                0
            };
        }
    }
    s.fleet.tab = Tab::Devices;
}

fn setup_studio(s: &mut State) {
    machines(s);
    let fleet = s.store.fleet.as_mut().unwrap();
    let studio = fleet
        .machines
        .iter_mut()
        .find(|m| m.machine.id.as_str() == "studio")
        .unwrap();
    studio.machine.os = "macos".into();
    studio.machine.arch = "aarch64".into();
    let host = studio.host.as_mut().unwrap();
    host.labels = labels(&[
        ("os", Some("macos"), true),
        ("arch", Some("arm64"), true),
        ("hardware", Some("Mac-Studio"), true),
        ("xcode", Some("16.4"), true),
        ("android-sdk", Some("35"), true),
        ("simlock", Some("0.11.0"), true),
    ]);
    for c in &mut host.capabilities {
        if matches!(c.key.as_str(), "xcode" | "ios") {
            c.state = CapState::Available;
            c.reason = None;
        }
    }
}

/// A device host with two free build slots and no Simlock.
pub fn simlock_missing(s: &mut State) {
    setup_studio(s);
    s.fleet.open_log = None;
    if let Some(fleet) = s.store.fleet.as_mut()
        && let Some(studio) = fleet
            .machines
            .iter_mut()
            .find(|m| m.machine.id.as_str() == "studio")
        && let Some(host) = studio.host.as_mut()
    {
        host.labels.retain(|l| l.key != "simlock");
        host.devices_leased = 0;
        host.roles.build_slots = 3;
        host.roles.three_d = true;
        for c in &mut host.capabilities {
            match c.key.as_str() {
                "baku" | "3d" => c.state = CapState::Available,
                "simlock" => {
                    c.state = CapState::Unavailable;
                    c.version = None;
                    c.reason = Some("Simlock isn't installed".into());
                }
                _ => {}
            }
        }
        host.problems = vec!["Simlock isn't installed".into()];
    }
    if let Some(fleet) = s.store.fleet.as_mut() {
        fleet.activity.leases.retain(|l| l.host.as_str() != "studio");
    }
    s.show_worker_tools("studio".into());
}

// Baku (B1)
fn caps(entries: &[(&str, CapState, Option<&str>, Option<&str>)]) -> Vec<Capability> {
    entries
        .iter()
        .map(|(key, state, reason, version)| Capability {
            key: (*key).into(),
            state: *state,
            reason: reason.map(Into::into),
            version: version.map(Into::into),
        })
        .collect()
}

/// `studio`'s Baku as `baku` says, 3D on.
fn studio_baku(s: &mut State, baku: (CapState, Option<&str>)) {
    setup_studio(s);
    if let Some(fleet) = s.store.fleet.as_mut()
        && let Some(host) = fleet
            .machines
            .iter_mut()
            .find(|m| m.machine.id.as_str() == "studio")
            .and_then(|m| m.host.as_mut())
    {
        host.roles.three_d = true;
        let role_reason = match baku.0 {
            CapState::Installing => Some("Baku is installing"),
            _ => baku.1,
        };
        host.capabilities = caps(&[
            ("3d", CapState::Unavailable, role_reason, None),
            ("baku", baku.0, baku.1, None),
            ("simlock", CapState::Available, None, Some("0.11.0")),
        ]);
    }
    // A Raspberry Pi: no Baku build for Linux on arm64, greyed with the reason.
    if let Some(fleet) = s.store.fleet.as_mut()
        && let Some(m) = fleet.machines.iter_mut().find(|m| m.machine.id.as_str() == "pi")
    {
        m.machine.status = ftll_protocol::machine::MachineStatus::Online;
        let mut host = m.host.clone().unwrap_or_default();
        host.capabilities = caps(&[
            (
                "3d",
                CapState::Unavailable,
                Some("3D needs macOS (Apple silicon) or Linux x86_64"),
                None,
            ),
            (
                "baku",
                CapState::Unavailable,
                Some("Baku needs macOS (Apple silicon) or Linux x86_64"),
                None,
            ),
        ]);
        m.host = Some(host);
    }
}

/// A Mac Studio installing Baku by itself.
pub fn baku_installing(s: &mut State) {
    studio_baku(s, (CapState::Installing, Some("Installing Baku")));
}

/// A Mac Studio whose Baku install failed, with Retry.
pub fn baku_failed(s: &mut State) {
    studio_baku(s, (CapState::Failed, Some("the download failed (HTTP 503)")));
}

/// The same, asking to confirm.
pub fn simlock_confirm(s: &mut State) {
    simlock_missing(s);
    s.ask_simlock("studio".into());
}

/// A frame of the recorded h264 screen, decoded by `ftll-video` into a surface as a live
/// mirror's are: the first picture, or the `n`th.
fn decoded_h264(n: usize) -> Option<Picture> {
    let stream = ftll_video::simlock_frames_from_annexb(
        include_bytes!("../../../ftll-video/tests/fixtures/screen.h264"),
        360,
        780,
        10,
    );
    let frames = ftll_video::FrameSplitter::new().push(&stream).ok()?;
    let surface = rune::NativeSurface::new();
    let mut decoder = ftll_video::Decoder::for_surface(surface.clone());
    frames
        .iter()
        .filter_map(|f| decoder.push(f).ok().flatten())
        .nth(n)?;
    Some(Picture::Live {
        surface,
        fps: decoder.meta().map(|m| m.fps),
        interrupted: None,
    })
}

pub fn thread_device_waiting(s: &mut State) {
    thread_device(s);
    s.fleet.pictures.clear();
}

/// The thread's Device tab drawing a decoded h264 frame, as a live mirror does.
pub fn thread_device_live(s: &mut State) {
    thread_device(s);
    if let Some(picture) = decoded_h264(12) {
        s.fleet.pictures.insert("ftll-t-stream-1".into(), picture);
    }
}

/// The last good picture while the connection recovers.
pub fn thread_device_interrupted(s: &mut State) {
    thread_device_live(s);
    if let Some(Picture::Live { interrupted, .. }) = s.fleet.pictures.get_mut("ftll-t-stream-1") {
        *interrupted = Some(super::mirror::Interruption::Connection);
    }
}

/// The Devices tab with both leases' mirrors drawing decoded frames.
pub fn devices_live(s: &mut State) {
    devices(s);
    for (lease, n) in [("ftll-t-stream-1", 3), ("ftll-t-copy-1", 20)] {
        if let Some(picture) = decoded_h264(n) {
            s.fleet.pictures.insert(lease.into(), picture);
        }
    }
}

/// One device filling the Devices tab.
pub fn device_focus(s: &mut State) {
    devices_preview(s);
    s.fleet.focus = Some("ftll-t-stream-1".into());
}

/// A thread whose agent leased an iPhone, its Device tab open.
// Builds (F2)
/// A thread with builds, its panel on Builds and the running one's log open.
pub fn thread_builds(s: &mut State) {
    crate::scenes::streaming(s);
    with_fleet(s);
    s.toggle_panel(crate::git::Tab::Builds);
}

pub fn thread_device(s: &mut State) {
    crate::scenes::streaming(s);
    with_fleet(s);
    s.toggle_panel(crate::git::Tab::Device);
}

// The stand-in frames: an app's screen as a device shows it, decoded once.

static IOS: std::sync::LazyLock<rune::Pixels> =
    std::sync::LazyLock::new(|| decoded(include_bytes!("../../assets/fleet/ios.png")));
static ANDROID: std::sync::LazyLock<rune::Pixels> =
    std::sync::LazyLock::new(|| decoded(include_bytes!("../../assets/fleet/android.png")));

fn decoded(png: &[u8]) -> rune::Pixels {
    let (w, h, rgba) = rune::image::png_rgba_bytes(png).expect("a scene's own picture");
    rune::Pixels::from_rgba(w, h, rgba)
}

/// Stand-in frame `n`: the picture a leased device's stream would decode to.
pub fn frame(n: u8, _platform: Platform, _width: f32, _height: f32) -> rune::Pixels {
    if n == 0 { IOS.clone() } else { ANDROID.clone() }
}
