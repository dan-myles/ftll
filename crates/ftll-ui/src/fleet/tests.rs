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
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    scene(&mut state);
    state.outbox = Some(recorder.clone());
    let mut rt = Runtime::new(
        state,
        view,
        (1180.0, 760.0),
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
        rt.find("roles-build-this-mac").is_some(),
        "a build host says so on its tile"
    );

    press(&mut rt, "fleet-tabs-Builds");
    assert_eq!(rt.state.fleet.tab, Tab::Builds);
    assert!(rt.find("build-b-ios").is_some(), "a running build shows");
    assert!(rt.find("build-log-b-ios").is_some(), "with its last log lines");
    assert!(rt.find("machines-list").is_none(), "the tiles give way");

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
    // studio hosts devices; turning that off is a setting for studio, nowhere else.
    press(&mut rt, "role-devices-studio");
    let sent = sent.0.lock().unwrap();
    assert_eq!(
        sent.last(),
        Some(&Command::Settings(settings::Command::Set {
            key: ftll_protocol::fleet::DEVICES.into(),
            level: Level::Machine {
                machine: "studio".into()
            },
            value: Some(serde_json::Value::Bool(false)),
            expect: None,
        }))
    );
}

#[test]
fn a_device_card_opens_its_mirror_large_and_goes_back() {
    let mut rt = runtime(scenes::devices);
    press(&mut rt, "device-screen-ftll-t-copy-1");
    assert_eq!(rt.state.fleet.focus.as_deref(), Some("ftll-t-copy-1"));
    assert!(rt.find("device-focus-screen").is_some());
    press(&mut rt, "device-focus-back");
    assert!(rt.find("device-cards").is_some());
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
}

#[test]
fn setting_simlock_up_asks_first_then_sends_and_shows_what_it_did() {
    let (mut rt, sent) = runtime_with(scenes::simlock_missing);
    press(&mut rt, "simlock-setup-studio");
    assert!(
        rt.find("simlock-confirm-studio").is_some(),
        "it says what happens first"
    );
    assert!(
        sent.0.lock().unwrap().is_empty(),
        "nothing is sent before the confirmation"
    );
    press(&mut rt, "simlock-go-studio");
    let id = {
        let sent = sent.0.lock().unwrap();
        assert_eq!(
            sent.last(),
            Some(&Command::Fleet(ftll_protocol::fleet::Command::Setup {
                machine: "studio".into()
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
}

#[test]
fn a_machine_without_roles_shows_no_switch() {
    let rt = runtime(crate::machines::scenes::screen);
    assert!(rt.find("fleet-tabs").is_none());
}

#[test]
fn a_thread_holding_a_device_gets_a_device_tab_until_the_lease_ends() {
    let mut rt = runtime(scenes::thread_device);
    assert!(
        rt.find("device-screen").is_some(),
        "the mirror shows in the panel"
    );
    assert!(rt.find("panel-tab-device").is_some());

    rt.update(|s, _| s.store.fleet.as_mut().unwrap().activity.leases.clear());
    rt.frame(1.0 / 60.0);
    assert!(rt.find("panel-tab-device").is_none(), "no lease, no tab");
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
