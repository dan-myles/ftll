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

    rt.state.fleet.activity.leases.clear();
    rt.frame(1.0 / 60.0);
    assert!(rt.find("panel-tab-device").is_none(), "no lease, no tab");
}
