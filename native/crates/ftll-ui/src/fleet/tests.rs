//! Build hosts and device mirrors, driven as a person would: the Machines screen's switch moves
//! between machines, builds and devices, and a thread holding a device gets a Device tab that
//! goes away with the lease.

use std::sync::{Arc, Mutex};

use ftll_client::Outbox;
use ftll_protocol::settings::{self, Level};
use ftll_protocol::{Command, Delivery, RequestId, ThreadId};
use rune::{Env, Runtime};

use super::{Tab, scenes};
use crate::app::{self, State};
use crate::view;

#[derive(Default)]
struct Recorder(Mutex<Vec<Command>>);

impl Outbox for Recorder {
    fn send(&self, command: Command) -> RequestId {
        let mut sent = self.0.lock().unwrap();
        sent.push(command);
        RequestId(format!("r{}", sent.len()))
    }

    fn resend(&self, _: RequestId, _: Command, _: Delivery) {}

    fn watch(&self, _: ThreadId) {}

    fn unwatch(&self, _: ThreadId) {}
}

fn runtime(scene: fn(&mut State)) -> Runtime<State> {
    runtime_with(scene).0
}

fn runtime_with(scene: fn(&mut State)) -> (Runtime<State>, Arc<Recorder>) {
    // Machines leads with the connection (O2), so the tabs' rows start lower.
    runtime_sized(scene, (1180.0, 900.0))
}

fn runtime_sized(scene: fn(&mut State), size: (f32, f32)) -> (Runtime<State>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    scene(&mut state);
    state.outbox = Some(recorder.clone());
    let mut rt = Runtime::new(
        state,
        view,
        size,
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.on_key = Some(app::on_key);
    rt.frame(0.0);
    (rt, recorder)
}

fn press(rt: &mut Runtime<State>, key: &str) {
    assert!(rt.find(key).is_some(), "{key} is on screen");
    rt.click(key);
    rt.frame(1.0 / 60.0);
}

#[test]
fn the_switch_moves_between_machines_builds_and_devices() {
    let mut rt = runtime(scenes::machines);
    assert!(rt.find("machines-list").is_some(), "Machines lists the tiles");
    assert!(
        rt.find("role-this-mac-build").is_some(),
        "a build host says so on its tile"
    );

    press(&mut rt, "fleet-tabs-Builds");
    assert_eq!(rt.state.fleet.tab, Tab::Builds);
    assert!(rt.find("build-b-ios").is_some(), "a running build shows");
    assert!(rt.find("build-log-b-ios").is_some(), "with its last log lines");
    // Each build says where it runs, and why there.
    let meta = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("build-meta-b-gradle.Running"))
        .and_then(|e| e.text)
        .unwrap_or_default();
    assert!(meta.contains("on studio, the build machine"), "{meta}");
    assert!(rt.find("machines-list").is_none(), "the tiles give way");
    press(&mut rt, "build-host");
    press(&mut rt, "build-host-studio");
    assert!(rt.find("build-b-ios").is_none() && rt.find("build-b-test").is_none());
    assert!(rt.find("build-log-b-gradle").is_some() && rt.find("build-b-done").is_some());
    assert!(rt.find("build-progress-b-ios.124-138").is_none());
    press(&mut rt, "build-host");
    press(&mut rt, "build-host-all");
    assert!(rt.find("build-b-ios").is_some() && rt.find("build-b-test").is_some());

    press(&mut rt, "fleet-tabs-Devices");
    assert!(
        rt.find("device-ftll-t-stream-1").is_some(),
        "a leased device shows as a card"
    );
    assert!(
        rt.find("device-host-studio").is_some(),
        "each device host has a row"
    );

    press(&mut rt, "fleet-tabs-Machines");
    assert!(rt.find("machines-list").is_some());
}

#[test]
fn a_tile_switch_sets_the_role_for_that_machine_alone() {
    let (mut rt, sent) = runtime_with(scenes::machines);
    // studio is a build and simulator machine: its tile says it runs no threads, and why.
    // A caption's key, or its key and its words (`key.words`, as motion keys them).
    let words = |rt: &Runtime<State>, key: &str| {
        rt.elements()
            .into_iter()
            .filter(|e| e.text.is_some())
            .find(|e| {
                e.key
                    .as_deref()
                    .is_some_and(|k| k == key || k.starts_with(&format!("{key}.")))
            })
            .and_then(|e| e.text)
    };
    // A channel: a fixed name, its figure, and its whole state in its label.
    let label = |rt: &Runtime<State>, key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .and_then(|e| e.label)
    };
    assert_eq!(words(&rt, "role-studio-threads-name").as_deref(), Some("Threads"));
    assert_eq!(words(&rt, "role-studio-threads-figure").as_deref(), Some("off"));
    assert_eq!(
        label(&rt, "role-studio-threads").as_deref(),
        Some("Threads: Off: a build machine")
    );
    assert_eq!(
        label(&rt, "role-this-mac-threads").as_deref(),
        Some("Threads: Runs threads")
    );
    let set = |key: &str, machine: &str, on: bool| {
        Command::Settings(settings::Command::Set {
            key: key.into(),
            level: Level::Machine {
                machine: machine.into(),
            },
            value: Some(serde_json::Value::Bool(on)),
            expect: None,
        })
    };
    // Each switch is a setting for that machine, nowhere else.
    press(&mut rt, "role-studio-devices");
    assert_eq!(
        sent.0.lock().unwrap().last(),
        Some(&set(ftll_protocol::fleet::DEVICES, "studio", false))
    );
    press(&mut rt, "role-studio-threads");
    assert_eq!(
        sent.0.lock().unwrap().last(),
        Some(&set(ftll_protocol::fleet::THREADS, "studio", true))
    );
}

#[test]
fn a_device_card_opens_its_mirror_large_and_goes_back() {
    let mut rt = runtime(scenes::devices);
    assert!(rt.find("device-summary.2 active leases on studio").is_some());
    assert!(rt.find("device-status-ftll-t-copy-1.Connecting").is_some());
    press(&mut rt, "device-screen-ftll-t-copy-1");
    assert_eq!(rt.state.fleet.focus.as_deref(), Some("ftll-t-copy-1"));
    assert!(rt.find("device-focus-screen").is_some());
    press(&mut rt, "device-focus-back");
    assert!(rt.find("device-cards").is_some());

    rt.set_system_reduced_motion(true);
    press(&mut rt, "device-open-ftll-t-stream-1");
    assert!(rt.find("device-focus-status.Connecting").is_some());
    let mut fleet = rt.state.store.fleet.clone().unwrap();
    fleet
        .activity
        .leases
        .retain(|lease| lease.id != "ftll-t-stream-1");
    rt.update(|s, _| {
        s.apply(ftll_client::Update::Stream {
            topic: ftll_client::Topic::Fleet,
            item: ftll_protocol::StreamItem::Fleet(Box::new(fleet)),
        });
    });
    rt.frame(1. / 60.);
    assert!(rt.find("device-summary.1 active lease on studio").is_some());
    assert!(
        rt.state.fleet.focus.is_none(),
        "the remaining device needs its own watch"
    );
    press(&mut rt, "device-manage-studio");
    assert!(rt.find("role-studio-devices").is_some());
}

#[test]
fn release_sends_the_commanders_release_for_that_lease() {
    let (mut rt, sent) = runtime_with(scenes::devices);
    press(&mut rt, "device-release-ftll-t-copy-1");
    assert_eq!(
        sent.0.lock().unwrap().last(),
        Some(&Command::Fleet(ftll_protocol::fleet::Command::Release {
            lease: "ftll-t-copy-1".into()
        }))
    );
    press(&mut rt, "device-open-ftll-t-stream-1");
    press(&mut rt, "device-focus-release");
    assert!(rt.find("device-cards").is_some());
    assert_eq!(
        sent.0.lock().unwrap().last(),
        Some(&Command::Fleet(ftll_protocol::fleet::Command::Release {
            lease: "ftll-t-stream-1".into()
        }))
    );
}

#[test]
fn setting_simlock_up_asks_first_then_sends_and_shows_what_it_did() {
    let (mut rt, sent) = runtime_sized(scenes::simlock_missing, (1180.0, 1000.0));
    press(&mut rt, "simlock-setup-studio");
    assert!(
        rt.find("simlock-confirm-studio").is_some(),
        "it says what happens first"
    );
    assert!(
        sent.0.lock().unwrap().is_empty(),
        "nothing is sent before the confirmation"
    );
    press(&mut rt, "simlock-cancel-studio");
    assert!(!rt.state.machines_dialog());
    rt.set_system_reduced_motion(true);
    press(&mut rt, "tools-manage");
    press(&mut rt, "simlock-setup-studio");
    assert!(rt.state.machines_dialog());
    let online = rt.state.store.fleet.clone().unwrap();
    let mut offline = online.clone();
    offline
        .machines
        .iter_mut()
        .find(|m| m.machine.id.as_str() == "studio")
        .unwrap()
        .machine
        .status = ftll_protocol::machine::MachineStatus::Offline;
    rt.update(move |s, _| crate::machines::scenes::with_fleet(s, offline));
    rt.frame(1. / 60.);
    assert!(!rt.state.machines_dialog());
    assert!(rt.find("simlock-setup-studio").is_none());
    assert!(sent.0.lock().unwrap().is_empty());
    rt.update(move |s, _| crate::machines::scenes::with_fleet(s, online));
    rt.frame(1. / 60.);
    press(&mut rt, "fleet-overview");
    press(&mut rt, "show-tools-studio");
    rt.frame(1. / 60.);
    press(&mut rt, "simlock-setup-studio");
    press(&mut rt, "simlock-go-studio");
    let id = {
        let sent = sent.0.lock().unwrap();
        assert_eq!(
            sent.last(),
            Some(&Command::Fleet(ftll_protocol::fleet::Command::Setup {
                machine: "studio".into(),
                tool: ftll_protocol::fleet::Tool::Simlock,
            }))
        );
        RequestId(format!("r{}", sent.len()))
    };
    rt.frame(1.0 / 60.0);
    assert!(rt.find("simlock-running-studio").is_some());
    rt.update(move |s, _| {
        s.apply(ftll_client::Update::Replied {
            request: id.clone(),
            reply: ftll_protocol::Reply::Fleet(ftll_protocol::fleet::Reply::SetUp {
                steps: vec!["Simlock answers at http://127.0.0.1:4701".into()],
            }),
        })
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.find("simlock-said-studio").is_some());
    press(&mut rt, "tools-builds");
    assert!(
        matches!(sent.0.lock().unwrap().last(), Some(Command::Settings(settings::Command::Set {
        key, level: Level::Machine { machine }, value: Some(serde_json::Value::Bool(false)), ..
    })) if key == ftll_protocol::fleet::BUILD && machine.as_str() == "studio")
    );
}

#[test]
fn a_machine_without_roles_shows_no_build_or_device_tab() {
    fn no_roles(s: &mut State) {
        crate::machines::scenes::screen(s);
        if let Some(fleet) = s.store.fleet.as_mut() {
            for m in &mut fleet.machines {
                m.host = None;
            }
        }
    }
    let rt = runtime(no_roles);
    // The Map and the tiles only: no Builds or Devices without a machine that holds them.
    assert!(rt.find("fleet-tabs").is_some());
    assert_eq!(
        super::view::tabs(&rt.state),
        [super::Tab::Map, super::Tab::Machines]
    );
}

#[test]
fn a_thread_holding_a_device_gets_a_device_tab_until_the_lease_ends() {
    let (mut rt, sent) = runtime_with(scenes::thread_device_waiting);
    assert!(rt.find("device-stream.Waiting for the first frame").is_some());
    assert!(
        rt.find("device-screen").is_some(),
        "the mirror shows in the panel"
    );
    assert!(rt.find("panel-tab-device").is_some());

    press(&mut rt, "device-copy");
    assert_eq!(rt.take_copy_request().as_deref(), Some("iPhone 16 Pro · Iris"));
    press(&mut rt, "device-collapse");
    assert!(!rt.state.git.open);
    press(&mut rt, "thread-device");
    press(&mut rt, "device-release");
    assert_eq!(
        sent.0.lock().unwrap().last(),
        Some(&Command::Fleet(ftll_protocol::fleet::Command::Release {
            lease: "ftll-t-stream-1".into()
        }))
    );
    assert!(
        rt.state.thread_lease().is_some(),
        "wait for the fleet to confirm release"
    );
    let mut fleet = rt.state.store.fleet.clone().unwrap();
    fleet.activity.leases.retain(|l| l.id != "ftll-t-stream-1");
    rt.update(move |s, _| crate::machines::scenes::with_fleet(s, fleet));
    rt.frame(1.0 / 60.0);
    assert!(rt.find("panel-tab-device").is_none(), "no lease, no tab");
    assert!(rt.find("thread-device").is_none());
    assert!(!rt.state.git.open, "the empty inspector closes after release");
}

// Builds (F2)
/// The Builds tab acts: Cancel asks the commander to stop a build; Log opens its log and reads it
/// a page at a time, reads on when the fleet says it grew, and drops a page that arrives after
/// the log was closed.
#[test]
fn a_build_is_cancelled_and_its_log_read_as_it_grows() {
    use ftll_client::Update;
    use ftll_protocol::build::{Command as BuildCommand, Reply as BuildReply};
    use ftll_protocol::{Reply, StreamItem};

    let (mut rt, sent) = runtime_with(scenes::builds);
    let last = |sent: &Recorder| sent.0.lock().unwrap().last().cloned();
    press(&mut rt, "build-cancel-b-ios");
    assert_eq!(
        last(&sent),
        Some(Command::Build(BuildCommand::Cancel {
            build: "b-ios".into()
        }))
    );

    // The scene's open log closes; the gradle build's opens and is read from the start.
    rt.state.fleet.logs.clear();
    press(&mut rt, "build-log-toggle-b-gradle");
    let read = |after| {
        Some(Command::Build(BuildCommand::Logs {
            build: "b-gradle".into(),
            after,
        }))
    };
    assert_eq!(last(&sent), read(0));
    let request = rt.state.fleet.reading.clone().unwrap().0;
    let page = |request: &RequestId, text: &str, from, next| Update::Replied {
        request: request.clone(),
        reply: Reply::Build(BuildReply::Log {
            build: "b-gradle".into(),
            text: text.into(),
            from,
            next,
            len: next,
        }),
    };
    rt.state
        .apply(page(&request, "> Task :app:compile\n> Task :app:dex", 0, 36));
    rt.frame(2.0 / 60.0);
    assert_eq!(
        rt.state.fleet.logs["b-gradle"],
        ["> Task :app:compile", "> Task :app:dex"]
    );
    assert!(rt.find("build-log-b-gradle").is_some());

    // The fleet says the log grew: the next page goes on from byte 36, finishing the cut line.
    let mut fleet = rt.state.store.fleet.clone().unwrap();
    for build in &mut fleet.activity.builds {
        if build.id == "b-gradle" {
            build.log_len = 60;
        }
    }
    rt.state.apply(Update::Stream {
        topic: ftll_client::Topic::Fleet,
        item: StreamItem::Fleet(Box::new(fleet)),
    });
    assert_eq!(last(&sent), read(36));
    let request = rt.state.fleet.reading.clone().unwrap().0;
    rt.state
        .apply(page(&request, "Debug\nBUILD SUCCESSFUL\n", 36, 60));
    assert_eq!(
        rt.state.fleet.logs["b-gradle"],
        [
            "> Task :app:compile",
            "> Task :app:dexDebug",
            "BUILD SUCCESSFUL",
            ""
        ]
    );
    assert_eq!(rt.state.fleet.reading, None, "all of it is read");

    // A page for a log that was closed meanwhile changes nothing.
    rt.state.fleet.read.insert("b-gradle".into(), 0);
    rt.state.fleet.logs.clear();
    press(&mut rt, "build-log-toggle-b-gradle");
    press(&mut rt, "build-log-toggle-b-gradle");
    let stale = rt.state.fleet.reading.clone().unwrap().0;
    press(&mut rt, "build-log-toggle-b-gradle");
    rt.state.apply(page(&stale, "late", 0, 4));
    assert!(rt.state.fleet.logs.get("b-gradle").is_none_or(Vec::is_empty));
    assert!(rt.find("build-log-b-gradle").is_none(), "closed");
}

/// An outbox that serves one device's recorded screen and passes on the input the app sends it,
/// ending the stream when the app lets go, as the client's driver does.
#[derive(Default)]
struct Screens {
    input: Mutex<Option<std::sync::mpsc::Receiver<ftll_protocol::fleet::Input>>>,
    watched: Mutex<Vec<String>>,
}

impl Outbox for Screens {
    fn send(&self, _: Command) -> RequestId {
        RequestId("r".into())
    }

    fn resend(&self, _: RequestId, _: Command, _: Delivery) {}

    fn watch(&self, _: ThreadId) {}

    fn unwatch(&self, _: ThreadId) {}

    fn screen(&self, lease: String) -> Option<(ftll_client::ScreenHandle, ftll_client::ScreenEvents)> {
        let (handle, mut input) = ftll_client::ScreenHandle::channel();
        let (forward, taken) = std::sync::mpsc::channel();
        *self.input.lock().unwrap() = Some(taken);
        self.watched.lock().unwrap().push(lease);
        let (events, rx) = tokio::sync::mpsc::channel(ftll_client::screen::EVENTS);
        let stream = ftll_video::simlock_frames_from_annexb(
            include_bytes!("../../../ftll-video/tests/fixtures/screen.h264"),
            360,
            780,
            10,
        );
        std::thread::spawn(move || {
            let _ = events.blocking_send(ftll_client::ScreenEvent::Watching);
            for chunk in stream.chunks(16 * 1024) {
                if events
                    .blocking_send(ftll_client::ScreenEvent::Bytes(chunk.to_vec()))
                    .is_err()
                {
                    return;
                }
            }
            // Held open, as a live device's screen is, until the app lets go of its handle.
            while let Some(message) = input.blocking_recv() {
                let _ = forward.send(message);
            }
        });
        Some((handle, rx))
    }
}

/// The thread's Device tab watches its device: the recorded screen decodes into the mirror, a
/// press at its middle touches the device's middle, and closing the panel stops watching and
/// gives the decoder session back.
#[test]
fn the_device_tab_mirrors_the_screen_takes_a_touch_and_stops_watching_when_closed() {
    let screens = Arc::new(Screens::default());
    let mut state = State::default();
    scenes::thread_device(&mut state);
    // The live stream, not the scene's stand-in picture.
    state.fleet.pictures.clear();
    state.outbox = Some(screens.clone());
    let mut rt = Runtime::new(
        state,
        view,
        (1440.0, 904.0),
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.poll = Some(crate::app::poll);
    rt.frame(0.0);
    assert_eq!(
        *screens.watched.lock().unwrap(),
        vec!["ftll-t-stream-1".to_owned()]
    );

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        rt.frame(1.0 / 60.0);
        match super::mirror::picture(&rt.state, "ftll-t-stream-1") {
            super::mirror::Picture::Live { .. } => break,
            super::mirror::Picture::Failed(why) => panic!("{why}"),
            _ => {}
        }
        assert!(std::time::Instant::now() < deadline, "no picture arrived");
        std::thread::yield_now();
    }
    assert_eq!(rt.state.fleet.watches["ftll-t-stream-1"].size, (360, 780));
    assert!(ftll_video::live_sessions() >= 1, "the watch decodes");
    assert!(rt.find("device-stream.Live · 10 fps").is_some());

    rt.click("device-screen");
    rt.frame(1.0 / 60.0);
    let input = screens.input.lock().unwrap().take().unwrap();
    let touches: Vec<_> = std::iter::from_fn(|| input.recv_timeout(std::time::Duration::from_secs(60)).ok())
        .take(2)
        .map(|i| match i {
            ftll_protocol::fleet::Input::Touch { phase, x, y } => (phase, x, y),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(touches[0].0, ftll_protocol::fleet::Touch::Begin);
    assert_eq!(touches[1].0, ftll_protocol::fleet::Touch::End);
    // The middle of the box is the middle of the fitted picture is the middle of the device.
    let (_, x, y) = touches[0];
    assert!((x - 180.0).abs() < 2.0 && (y - 390.0).abs() < 2.0, "{x}, {y}");

    // The press gave the mirror the keyboard: typing goes to the device as HID key presses,
    // Shift around the capital, and a scroll over the picture scrolls the device.
    use ftll_protocol::fleet::Input;
    rt.key(rune::KeyEvent {
        key: rune::Key::Text("Hi".into()),
        mods: rune::Mods::default(),
    });
    rt.key(rune::KeyEvent {
        key: rune::Key::Enter,
        mods: rune::Mods::default(),
    });
    let screen = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("device-screen"))
        .unwrap()
        .rect;
    let mut wheel = rune::WheelEvent::default();
    wheel.dy = -40.0;
    wheel.x = screen[0] + screen[2] / 2.0;
    wheel.y = screen[1] + screen[3] / 2.0;
    wheel.precise = true;
    rt.wheel_event(wheel);
    rt.frame(1.0 / 60.0);
    let next = || input.recv_timeout(std::time::Duration::from_secs(60)).unwrap();
    let typed: Vec<Input> = (0..8).map(|_| next()).collect();
    let key = |down, usage| Input::Key { down, usage };
    assert_eq!(
        typed,
        [
            key(true, 0xE1),
            key(true, 0x0B),
            key(false, 0x0B),
            key(false, 0xE1),
            key(true, 0x0C),
            key(false, 0x0C),
            key(true, 0x28),
            key(false, 0x28),
        ],
        "H, i, Enter"
    );
    match next() {
        Input::Scroll { dy, x, y, .. } => {
            assert!(dy != 0.0, "the wheel moved");
            assert_eq!((x, y), (180.0, 390.0), "at the device's middle");
        }
        other => panic!("{other:?}"),
    }

    // Closing the panel drops the watch: the stream ends and its decoder session goes.
    rt.update(|s, _| s.git.open = false);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.fleet.watches.is_empty());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while ftll_video::live_sessions() != 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "a decoder session outlived its watch"
        );
        std::thread::yield_now();
    }
}

/// In a short window the whole device screen still shows: it fits between the keys and the
/// lease footer, scaled down, never under either.
#[test]
fn a_short_window_scales_the_mirror_down_between_the_keys_and_the_footer() {
    let mut state = State::default();
    scenes::thread_device(&mut state);
    let mut rt = Runtime::new(
        state,
        view,
        (1440.0, 520.0),
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.frame(0.0);
    let rect = |key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .unwrap_or_else(|| panic!("{key} is drawn"))
            .rect
    };
    let (keys, screen, foot) = (rect("device-keys"), rect("device-screen"), rect("device-foot"));
    assert!(keys[1] + keys[3] <= screen[1] + 0.5, "{keys:?} {screen:?}");
    assert!(screen[1] + screen[3] <= foot[1] + 0.5, "{screen:?} {foot:?}");
    // The picture fits inside: a 1206 × 2622 screen scaled to the box shows whole.
    let (_, _, scale) = super::mirror::fit(screen[2], screen[3], 1206.0, 2622.0);
    assert!(scale > 0.0 && 2622.0 * scale <= screen[3] + 0.5 && 1206.0 * scale <= screen[2] + 0.5);
    press(&mut rt, "device-expand");
    assert_eq!(rt.state.fleet.focus.as_deref(), Some("ftll-t-stream-1"));
    assert!(rt.find("device-focus-screen").is_some());
    assert!(!rt.state.git.open);
}

/// A thread with builds gets a Builds tab in its panel, where its builds' logs open as in the
/// Builds tab; a finished build's open log lists its artifacts; and a cancelled build loses its
/// Cancel once the fleet says it is cancelling.
#[test]
fn a_threads_builds_open_in_its_panel_with_artifacts_and_cancel() {
    let (mut rt, sent) = runtime_with(scenes::thread_builds);
    assert!(
        rt.find("panel-tab-builds").is_some(),
        "the thread has a Builds tab"
    );
    assert!(rt.find("thread-builds").is_some());
    assert!(
        rt.find("build-b-ios").is_some() && rt.find("build-b-failed").is_some(),
        "its own builds"
    );
    assert!(rt.find("build-b-gradle").is_none(), "not another thread's");

    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("build-progress-b-ios.124-138")
                && e.text.as_deref() == Some("124 of 138 targets complete"))
    );
    // The failed build's log opens and is read from the start.
    press(&mut rt, "build-log-toggle-b-failed");
    assert_eq!(
        sent.0.lock().unwrap().last().cloned(),
        Some(Command::Build(ftll_protocol::build::Command::Logs {
            build: "b-failed".into(),
            after: 0
        }))
    );
    assert!(rt.find("build-log-b-failed").is_some());

    // Cancel goes away once the commander says the build is stopping.
    press(&mut rt, "build-cancel-b-ios");
    let fleet = rt.state.store.fleet.as_mut().unwrap();
    for build in &mut fleet.activity.builds {
        if build.id == "b-ios" {
            build.cancelling = true;
        }
    }
    // State changed outside an event, as a fleet update does: draw again.
    rt.invalidate();
    rt.frame(3.0 / 60.0);
    assert!(rt.find("build-cancel-b-ios").is_none(), "no second cancel");

    // In the fleet's Builds tab, a finished build's open log lists what it kept.
    let (mut rt, _) = runtime_with(scenes::builds);
    press(&mut rt, "build-log-toggle-b-done");
    assert!(rt.find("build-log-b-done").is_some());
    assert!(
        rt.find("build-artifact-b-done-0").is_some(),
        "the artifact it kept"
    );
    assert_eq!(super::view::size_words(18_400_000), "17.5 MB");
}

/// An outbox serving the recorded screen twenty times over, as a device left on would.
struct LongScreen;

impl Outbox for LongScreen {
    fn send(&self, _: Command) -> RequestId {
        RequestId("r".into())
    }

    fn resend(&self, _: RequestId, _: Command, _: Delivery) {}

    fn watch(&self, _: ThreadId) {}

    fn unwatch(&self, _: ThreadId) {}

    fn screen(&self, _: String) -> Option<(ftll_client::ScreenHandle, ftll_client::ScreenEvents)> {
        let (handle, mut input) = ftll_client::ScreenHandle::channel();
        let (events, rx) = tokio::sync::mpsc::channel(ftll_client::screen::EVENTS);
        let clip = include_bytes!("../../../ftll-video/tests/fixtures/screen.h264");
        let long: Vec<u8> = clip.iter().copied().cycle().take(clip.len() * 20).collect();
        let stream = ftll_video::simlock_frames_from_annexb(&long, 360, 780, 60);
        std::thread::spawn(move || {
            let _ = events.blocking_send(ftll_client::ScreenEvent::Watching);
            for chunk in stream.chunks(2 * 1024) {
                if events
                    .blocking_send(ftll_client::ScreenEvent::Bytes(chunk.to_vec()))
                    .is_err()
                {
                    return;
                }
            }
            while input.blocking_recv().is_some() {}
        });
        Some((handle, rx))
    }
}

/// A new picture of the same size is only new pixels: it reaches the screen through
/// `Pixels::set`, without building the view again (Q2). Every picture rebuilt the whole app view
/// before, 0.84 ms a picture against 0.34.
#[test]
fn a_mirror_picture_repaints_without_building_the_view_again() {
    let mut state = State::default();
    scenes::thread_device(&mut state);
    state.fleet.pictures.clear();
    state.outbox = Some(Arc::new(LongScreen));
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, view, (1440.0, 904.0), env);
    rt.poll = Some(crate::app::poll);
    rt.frame(0.0);
    let picture = |rt: &Runtime<State>| match super::mirror::picture(&rt.state, "ftll-t-stream-1") {
        super::mirror::Picture::Live { surface, .. } => Some(surface.revision()),
        _ => None,
    };
    let (mut seen, mut pictures, mut quiet) = (None, 0, 0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while pictures < 8 {
        assert!(
            std::time::Instant::now() < deadline,
            "{pictures} pictures arrived"
        );
        let rebuilds = rt.stats.rebuilds;
        rt.frame(1.0 / 60.0);
        let now = picture(&rt);
        if now.is_some() && now != seen {
            // The first picture makes the mirror's pixels, which the view must place.
            if seen.is_some() {
                pictures += 1;
                quiet += usize::from(rt.stats.rebuilds == rebuilds);
            }
            seen = now;
        }
        std::thread::yield_now();
    }
    assert!(quiet > 0, "every one of {pictures} pictures built the view again");
}

/// An outbox whose screen breaks: five good pictures, then a keyframe with a bad NAL length,
/// then nothing until `resume`, then the rest from the next keyframe.
struct Glitch {
    resume: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl Outbox for Glitch {
    fn send(&self, _: Command) -> RequestId {
        RequestId("r".into())
    }

    fn resend(&self, _: RequestId, _: Command, _: Delivery) {}

    fn watch(&self, _: ThreadId) {}

    fn unwatch(&self, _: ThreadId) {}

    fn screen(&self, _: String) -> Option<(ftll_client::ScreenHandle, ftll_client::ScreenEvents)> {
        let resume = self.resume.lock().unwrap().take()?;
        let (handle, mut input) = ftll_client::ScreenHandle::channel();
        let (events, rx) = tokio::sync::mpsc::channel(ftll_client::screen::EVENTS);
        let stream = ftll_video::simlock_frames_from_annexb(
            include_bytes!("../../../ftll-video/tests/fixtures/screen.h264"),
            360,
            780,
            10,
        );
        let frames = ftll_video::FrameSplitter::new().push(&stream).unwrap();
        let keys: Vec<usize> = (0..frames.len())
            .filter(|&i| frames[i].tag == ftll_video::Tag::KEYFRAME)
            .collect();
        let encode = |frames: &[ftll_video::Frame]| -> Vec<u8> {
            frames
                .iter()
                .flat_map(|f| ftll_video::encode_frame(f.tag, &f.payload))
                .collect()
        };
        let mut broken = frames[keys[1]].payload.clone();
        broken[..4].copy_from_slice(&u32::MAX.to_be_bytes());
        let mut before = encode(&frames[..keys[0] + 5]);
        before.extend(ftll_video::encode_frame(ftll_video::Tag::KEYFRAME, &broken));
        let after = encode(&frames[keys[2]..]);
        std::thread::spawn(move || {
            let _ = events.blocking_send(ftll_client::ScreenEvent::Watching);
            let _ = events.blocking_send(ftll_client::ScreenEvent::Bytes(before));
            if resume.recv().is_ok() {
                let _ = events.blocking_send(ftll_client::ScreenEvent::Bytes(after));
            }
            if resume.recv().is_ok() {
                let _ = events.blocking_send(ftll_client::ScreenEvent::Interrupted);
            }
            if resume.recv().is_ok() {
                let _ = events.blocking_send(ftll_client::ScreenEvent::Watching);
                let _ = events.blocking_send(ftll_client::ScreenEvent::Bytes(stream));
            }
            while input.blocking_recv().is_some() {}
        });
        Some((handle, rx))
    }
}

/// A bad picture doesn't end the mirror: the last good picture stays, marked "Stream
/// interrupted", and the next keyframe brings the screen back unmarked.
#[test]
fn a_bad_picture_marks_the_mirror_interrupted_until_the_next_keyframe() {
    let (resume, gate) = std::sync::mpsc::channel();
    let mut state = State::default();
    scenes::thread_device(&mut state);
    state.fleet.pictures.clear();
    state.outbox = Some(Arc::new(Glitch {
        resume: Mutex::new(Some(gate)),
    }));
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, view, (1440.0, 904.0), env);
    rt.poll = Some(crate::app::poll);
    rt.frame(0.0);
    use super::mirror::Interruption;
    let until = |rt: &mut Runtime<State>, want: Option<Interruption>| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            rt.frame(1.0 / 60.0);
            match super::mirror::picture(&rt.state, "ftll-t-stream-1") {
                super::mirror::Picture::Live { interrupted, .. } if interrupted == want => return,
                super::mirror::Picture::Failed(why) => panic!("the mirror ended: {why}"),
                _ => {}
            }
            assert!(std::time::Instant::now() < deadline, "never interrupted={want:?}");
            std::thread::yield_now();
        }
    };
    until(&mut rt, Some(Interruption::Frame));
    assert!(rt.find("device-wait-keyframe").is_some());
    assert!(
        rt.find("device-screen-interrupted").is_some(),
        "no mark on the mirror"
    );
    resume.send(()).unwrap();
    until(&mut rt, None);
    assert!(rt.find("device-screen-interrupted").is_none());

    resume.send(()).unwrap();
    until(&mut rt, Some(Interruption::Connection));
    assert!(rt.find("device-reconnecting").is_some());
    assert!(rt.find("device-screen-interrupted").is_some());
    resume.send(()).unwrap();
    until(&mut rt, None);
    assert!(rt.find("device-screen-interrupted").is_none());
}

// Baku (B1)
/// A failed Baku install offers Retry, which sends the setup at once (the 3D setting is the
/// consent) and shows it installing; a machine Baku can't run on reads greyed with no switch.
#[test]
fn a_failed_baku_install_retries_from_the_tile_and_unsupported_machines_say_why() {
    let (mut rt, sent) = runtime_with(scenes::baku_failed);
    let pi = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("role-pi-3d"))
        .expect("pi's 3D channel");
    assert!(!pi.focusable, "no switch where Baku can't run");
    assert!(
        pi.label.is_some_and(|l| l.len() > "3D".len()),
        "but the reason shows"
    );
    assert_eq!(
        rt.elements()
            .into_iter()
            .filter(|e| e.text.is_some())
            .find(|e| e
                .key
                .as_deref()
                .is_some_and(|k| k.starts_with("role-pi-3d-figure.")))
            .and_then(|e| e.text)
            .as_deref(),
        Some("n/a")
    );
    press(&mut rt, "baku-retry-studio");
    assert_eq!(
        sent.0.lock().unwrap().last(),
        Some(&Command::Fleet(ftll_protocol::fleet::Command::Setup {
            machine: "studio".into(),
            tool: ftll_protocol::fleet::Tool::Baku,
        }))
    );
    rt.frame(1.0 / 60.0);
    assert!(rt.find("baku-retry-studio").is_none(), "one retry at a time");
    press(&mut rt, "role-studio-3d");
    assert_eq!(
        sent.0.lock().unwrap().last(),
        Some(&Command::Settings(settings::Command::Set {
            key: ftll_protocol::fleet::THREE_D.into(),
            level: Level::Machine {
                machine: "studio".into()
            },
            value: Some(serde_json::Value::Bool(false)),
            expect: None,
        }))
    );
}

/// Fleet roles (F1): what a kind of machine can't do shows on its tile, greyed with the reason,
/// never hidden. A Linux box says it can't do Xcode builds or iOS; a machine that can host no
/// devices says why in place of the Devices switch.
#[test]
fn a_tile_greys_what_its_machine_cant_do_with_the_reason() {
    let mut rt = runtime(scenes::machines);
    // A caption's key, or its key and its words (`key.words`, as motion keys them).
    let words = |rt: &Runtime<State>, key: &str| {
        rt.elements()
            .into_iter()
            .filter(|e| e.text.is_some())
            .find(|e| {
                e.key
                    .as_deref()
                    .is_some_and(|k| k == key || k.starts_with(&format!("{key}.")))
            })
            .and_then(|e| e.text)
    };
    // What a machine can't do waits in its tile's Details.
    press(&mut rt, "machine-details-studio");
    press(&mut rt, "machine-details-this-mac");
    // Each line in its place, in order.
    let cannot = |rt: &Runtime<State>, machine: &str| -> Vec<String> {
        let prefix = format!("roles-cannot-{machine}-");
        rt.elements()
            .into_iter()
            .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with(&prefix)))
            .filter_map(|e| e.text)
            .collect()
    };
    assert_eq!(
        cannot(&rt, "studio"),
        ["Xcode builds need macOS", "iOS simulators need macOS with Xcode"]
    );
    assert_eq!(
        cannot(&rt, "this-mac"),
        ["Android emulators need the Android SDK"]
    );
    rt.update(|s: &mut State, _| {
        let fleet = s.store.fleet.as_mut().expect("the scene's fleet");
        let host = fleet
            .machines
            .iter_mut()
            .find(|m| m.machine.id.as_str() == "studio")
            .and_then(|m| m.host.as_mut())
            .unwrap();
        host.roles.devices = false;
        for cap in &mut host.capabilities {
            if cap.key == "devices" {
                cap.state = ftll_protocol::fleet::CapState::Unavailable;
                cap.reason = Some("Devices need Xcode on macOS or the Android SDK".into());
            }
        }
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(words(&rt, "role-studio-devices-name").as_deref(), Some("Devices"));
    assert_eq!(words(&rt, "role-studio-devices-figure").as_deref(), Some("n/a"));
    let devices = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("role-studio-devices"))
        .expect("studio's Devices channel");
    assert_eq!(
        devices.label.as_deref(),
        Some("Devices need Xcode on macOS or the Android SDK")
    );
    assert!(!devices.focusable, "nothing to switch on");
}
