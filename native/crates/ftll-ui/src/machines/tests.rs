//! The Machines screen and its pieces, driven as a person would: the rail opens it, buttons
//! send the commander's commands, answers fill the dialogs, and stale answers change nothing.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Update};
use ftll_protocol::fleet::Duty;
use ftll_protocol::link::Role;
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::placement::{self, Place};
use ftll_protocol::{Command, Delivery, Reply, RequestId, RpcError, ThreadId};
use rune::{Env, Key, KeyEvent, Mods, Runtime, TextEdit};

use super::scenes;
use crate::app::{self, State};
use crate::view;

#[derive(Default)]
struct Recorder {
    sent: Mutex<Vec<Command>>,
    resent: Mutex<Vec<(RequestId, Command, Delivery)>>,
}

impl Outbox for Recorder {
    fn send(&self, command: Command) -> RequestId {
        let mut sent = self.sent.lock().unwrap();
        sent.push(command);
        RequestId(format!("r{}", sent.len()))
    }

    fn resend(&self, id: RequestId, command: Command, delivery: Delivery) {
        self.resent.lock().unwrap().push((id, command, delivery));
    }

    fn watch(&self, _: ThreadId) {}

    fn unwatch(&self, _: ThreadId) {}
}

#[derive(Default)]
struct Joins(Mutex<Vec<(String, u64)>>);

impl super::Connector for Joins {
    fn join(&self, link: String, attempt: u64) {
        self.0.lock().unwrap().push((link, attempt));
    }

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

/// Tall enough for a tile's roles and what its machine can't do (F1), with its actions below.
fn runtime(scene: fn(&mut State)) -> (Runtime<State>, Arc<Recorder>) {
    runtime_sized(scene, (1180.0, 1200.0))
}

/// [`runtime`] in a window `size` points big, for a screen whose control sits below 760 points.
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

fn key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
}

fn element(rt: &Runtime<State>, key: &str) -> Option<rune::ElementInfo> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

/// What the element keyed `key` reads, as Rune's tree says.
/// The words under `key`, or under `key.words` as motion keys words that change.
fn text(rt: &Runtime<State>, key: &str) -> Option<String> {
    element(rt, key).and_then(|e| e.text).or_else(|| {
        let words = format!("{key}.");
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .find(|e| e.key.as_deref().is_some_and(|k| k.starts_with(&words)))
            .and_then(|e| e.text)
    })
}

fn label(rt: &Runtime<State>, key: &str) -> Option<String> {
    element(rt, key).and_then(|e| e.label)
}

fn last(recorder: &Recorder) -> Command {
    recorder
        .sent
        .lock()
        .unwrap()
        .last()
        .cloned()
        .expect("a command went")
}

fn reply(rt: &mut Runtime<State>, request: &str, reply: Reply) {
    let request: RequestId = request.into();
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Replied { request, reply });
    });
    rt.frame(1.0 / 60.0);
}

#[test]
fn the_rail_opens_the_screen_and_each_machine_says_what_it_is_doing() {
    let (mut rt, _) = runtime(|s| {
        crate::scenes::projects(s);
        scenes::with_fleet(s, scenes::fleet());
    });
    assert!(rt.find("machines").is_none());
    press(&mut rt, "rail-machines");
    assert!(rt.find("machines").is_some(), "the screen takes the main column");
    assert_eq!(
        text(&rt, "fleet-summary").as_deref(),
        Some("3 machines · 4 threads")
    );
    press(&mut rt, "fleet-tabs-Machines");
    assert_eq!(text(&rt, "overview-online").as_deref(), Some("2 / 3"));
    assert_eq!(text(&rt, "overview-threads").as_deref(), Some("4"));
    assert_eq!(label(&rt, "manage-pi").as_deref(), Some("Details"));
    press(&mut rt, "manage-pi");
    assert_eq!(text(&rt, "satellite-mirror").as_deref(), Some("Unknown"));
    assert_eq!(text(&rt, "satellite-agent").as_deref(), Some("Offline"));
    press(&mut rt, "satellite-controls");
    assert!(element(&rt, "machine-actions-pi").is_some());
    press(&mut rt, "fleet-overview");
    rt.update(|s, _| {
        let mut f = scenes::fleet();
        f.machines
            .iter_mut()
            .find(|m| m.machine.id.as_str() == "studio")
            .unwrap()
            .machine
            .last_mirrored = Some(s.sidebar.now() - 240_000);
        scenes::with_fleet(s, f);
    });
    rt.frame(0.);
    press(&mut rt, "satellite-details-studio");
    assert_eq!(text(&rt, "satellite-mirror").as_deref(), Some("4 min ago"));
    press(&mut rt, "satellite-rename");
    assert!(element(&rt, "rename-field-studio").is_some());
    press(&mut rt, "rename-cancel-studio");
    press(&mut rt, "satellite-disconnect");
    assert!(element(&rt, "revoke-dialog").is_some());
    press(&mut rt, "revoke-cancel");
    press(&mut rt, "fleet-overview");
    press(&mut rt, "manage-studio");
    // O2: the page leads with the connection; the count follows it.
    assert_eq!(
        text(&rt, "machines-fact").as_deref(),
        Some("This Mac runs your construct")
    );
    assert!(
        text(&rt, "machines-count").is_some_and(|count| count.contains("3 machines, 2 online")),
        "{:?}",
        text(&rt, "machines-count")
    );
    assert_eq!(
        text(&rt, "machine-route-studio").as_deref(),
        Some("Relayed through the construct")
    );
    // A healthy backend and a loadout in sync wait in Details; what's pending shows.
    assert!(rt.find("machine-backend-studio").is_none());
    press(&mut rt, "machine-details-studio");
    press(&mut rt, "machine-details-this-mac");
    assert_eq!(
        text(&rt, "machine-backend-studio").as_deref(),
        Some("OpenCode 2.4.6")
    );
    assert_eq!(
        text(&rt, "machine-config-studio").as_deref(),
        Some("Waiting for studio to confirm loadout revision 7.")
    );
    assert_eq!(
        text(&rt, "machine-config-this-mac").as_deref(),
        Some("Loadout in sync, revision 7")
    );
    assert_eq!(text(&rt, "machine-load-pi").as_deref(), Some("Offline for 2 h"));
    assert!(
        rt.find("machine-backend-pi").is_none(),
        "an offline machine's backend says nothing"
    );
    assert!(
        rt.find("pending-dev_build").is_some(),
        "the machine asking to join waits on top"
    );

    // The sparser final row keeps the first row's column.
    let rect = |key| element(&rt, key).unwrap().rect;
    let home = rect("machine-this-mac");
    let pi = rect("machine-pi");
    let studio = rect("machine-studio");
    assert_eq!((home[0], home[2]), (pi[0], pi[2]));
    let button = rect("machine-actions-studio");
    assert!(
        button[0] >= studio[0]
            && button[0] + button[2] <= studio[0] + studio[2]
            && button[1] + button[3] < studio[1] + studio[3],
        "the action button leaves the card"
    );
    press(&mut rt, "machine-actions-this-mac");
    assert!(
        rt.find("revoke-this-mac").is_none(),
        "home has no device to revoke"
    );
    key(&mut rt, Key::Escape);
    press(&mut rt, "machine-actions-studio");
    let entering = element(&rt, "machine-actions-menu").unwrap().rect;
    for _ in 0..30 {
        rt.frame(1. / 60.);
    }
    let menu = element(&rt, "machine-actions-menu").unwrap().rect;
    assert!(entering[2] < menu[2], "{entering:?} to {menu:?}");
    assert_eq!(menu[2], 236.);
    for action in [
        "rename-studio",
        "threads-studio",
        "remirror-studio",
        "revoke-studio",
    ] {
        let button = element(&rt, action).unwrap().rect;
        assert!(
            button[0] >= menu[0]
                && button[0] + button[2] <= menu[0] + menu[2]
                && button[1] >= menu[1]
                && button[1] + button[3] < menu[1] + menu[3],
            "{action} leaves the menu"
        );
    }
    rt.click("remirror-studio");
    rt.frame(0.);
    assert!(element(&rt, "remirror-dialog").is_none(), "the mirror is current");
    press(&mut rt, "threads-studio");
    assert!(element(&rt, "machine-threads-empty").is_some());
    key(&mut rt, Key::Escape);

    // Opening a thread leaves the screen.
    rt.update(|s: &mut State, _| s.select("t-copy".into()));
    rt.frame(1.0 / 60.0);
    assert!(rt.find("machines").is_none());
}

#[test]
fn a_viewer_can_open_only_the_chosen_machines_threads() {
    let (mut rt, _) = runtime_sized(
        |s| {
            scenes::screen(s);
            s.store.fleet.as_mut().unwrap().admin = false;
        },
        (1440., 900.),
    );
    rt.set_system_reduced_motion(true);
    rt.frame(0.);
    press(&mut rt, "machine-actions-pi");
    assert_eq!(element(&rt, "machine-actions-menu").unwrap().rect[2], 236.);
    for key in ["rename-pi", "remirror-pi", "revoke-pi"] {
        assert!(element(&rt, key).is_none(), "{key} requires an administrator");
    }
    press(&mut rt, "threads-pi");
    let rows: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| e.key)
        .filter(|k| k.starts_with("machine-thread-"))
        .collect();
    assert_eq!(rows, ["machine-thread-t-copy"]);
    press(&mut rt, "machine-thread-t-copy");
    assert_eq!(rt.state.selected.as_ref().unwrap().as_str(), "t-copy");
    assert!(!rt.state.machines.open && !rt.state.machines_dialog());
}

#[test]
fn pairing_shows_the_commanders_link_and_drops_a_stale_answer() {
    let (mut rt, recorder) = runtime(crate::scenes::states::machines_loading);
    assert_eq!(text(&rt, "machines-fact").as_deref(), Some("Loading machines"));
    assert!(rt.find("pair-machine").is_none());
    rt.update(|s, _| crate::scenes::states::empty_fleet(s));
    rt.frame(0.);
    rt.settle_all();
    assert_eq!(
        text(&rt, "machines-fact").as_deref(),
        Some("Add your first machine")
    );
    assert!(text(&rt, "machines-line").is_some_and(|line| line.contains("Iris")));
    assert!(rt.find("pair-machine").is_some());
    assert!(rt.find("machine-tiles").is_none());
    assert!(rt.find("map-construct").is_none());
    rt.update(|s, _| crate::scenes::states::home_machine(s));
    rt.frame(0.);
    rt.settle_all();
    assert_eq!(
        text(&rt, "fleet-summary").as_deref(),
        Some("1 machine · 0 threads")
    );
    press(&mut rt, "fleet-tabs-Machines");
    press(&mut rt, "manage-this-mac");
    assert!(
        text(&rt, "machines-count").is_some_and(|count| count.contains("1 machine · Iris runs your threads")),
        "{:?}",
        text(&rt, "machines-count")
    );
    assert!(rt.find("machine-this-mac").is_some());
    press(&mut rt, "pair-machine");
    // A machine starts as a thread satellite: threads and 3D.
    assert_eq!(
        last(&recorder),
        Command::Machine(machine::Command::DevicePair {
            role: Role::Satellite,
            scopes: Vec::new(),
            ttl_secs: None,
            host: None,
            transport: None,
            fleet: Some(vec![Duty::Threads, Duty::ThreeD]),
        })
    );
    assert!(rt.find("pair-asking").is_some());
    // Switching to an app asks again; the first answer is stale.
    rt.update(|s: &mut State, _| s.pair(Role::Client));
    rt.frame(1.0 / 60.0);
    let pairing = |link: &str| machine::Pairing {
        link: link.into(),
        role: Role::Client,
        scopes: Vec::new(),
        expires: crate::scenes::SCENE_EPOCH + 5 * 3_600_000,
        fingerprint: String::new(),
        warning: None,
    };
    let old = "ftll://5f0c2a9e4b1d7c3e8a6f2b0d9c4e1a7b3f8d2c6e0a9b4f1d7e3c8a2b6f0d9e4c#aaaaaaaaaaaaaaaa";
    reply(
        &mut rt,
        "r1",
        Reply::Pairing {
            pairing: pairing(old),
        },
    );
    assert!(rt.find("pairing-qr").is_none(), "the stale link is never shown");
    let new = "ftll://5f0c2a9e4b1d7c3e8a6f2b0d9c4e1a7b3f8d2c6e0a9b4f1d7e3c8a2b6f0d9e4c#bbbbbbbbbbbbbbbb";
    reply(
        &mut rt,
        "r2",
        Reply::Pairing {
            pairing: pairing(new),
        },
    );
    assert!(rt.find("pair-masked").is_some());
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.label.as_deref() == Some(new) || e.text.as_deref() == Some(new))
    );
    key(&mut rt, Key::Enter);
    assert_eq!(rt.take_copy_request().as_deref(), Some(new));
    press(&mut rt, "pair-reveal");
    assert!(rt.find("pairing-qr").is_some(), "the link as a QR code");
    assert_eq!(label(&rt, "pairing-link").as_deref(), Some(new));
    press(&mut rt, "pair-reveal");
    assert!(element(&rt, "pairing-link").is_none());
    rt.update(|s, _| s.sidebar.clock = Some(crate::scenes::SCENE_EPOCH + 6 * 3_600_000));
    rt.frame(0.);
    key(&mut rt, Key::Enter);
    assert!(rt.take_copy_request().is_none());
    press(&mut rt, "pair-refresh");
    assert!(rt.find("pair-asking").is_some());
    key(&mut rt, Key::Escape);
    assert!(rt.state.machines.pair.is_none(), "Escape closes it");
}

#[test]
fn approving_compares_the_phrase_first_and_revoking_asks_first() {
    let (mut rt, recorder) = runtime(scenes::screen);
    press(&mut rt, "review-dev_build");
    assert!(rt.find("pairing-phrase").is_some(), "the six words to compare");
    assert!(
        recorder.sent.lock().unwrap().is_empty(),
        "nothing goes before the comparison"
    );
    key(&mut rt, Key::Enter);
    assert_eq!(
        last(&recorder),
        Command::Machine(machine::Command::DeviceApprove {
            device: "dev_build".into(),
            scopes: None,
        })
    );
    assert!(rt.state.machines.approve.is_none());

    press(&mut rt, "machine-actions-studio");
    press(&mut rt, "revoke-studio");
    assert!(rt.find("revoke-dialog").is_some());
    press(&mut rt, "revoke-yes");
    assert_eq!(
        last(&recorder),
        Command::Machine(machine::Command::DeviceRevoke {
            device: "dev_studio".into()
        })
    );
    rt.update(|s: &mut State, _| {
        s.apply(Update::Failed {
            request: "r2".into(),
            command: None,
            error: RpcError::new(ftll_protocol::ErrorCode::Forbidden, "needs admin"),
        })
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.find("machines-error").is_some(), "a refusal says why");
}

#[test]
fn renaming_sends_the_new_name_and_an_unchanged_one_sends_nothing() {
    let (mut rt, recorder) = runtime(scenes::screen);
    press(&mut rt, "machine-actions-studio");
    press(&mut rt, "rename-studio");
    assert!(rt.find("rename-field-studio").is_some());
    press(&mut rt, "rename-save-studio");
    assert!(
        recorder.sent.lock().unwrap().is_empty(),
        "the same name goes nowhere"
    );

    rt.poll = Some(crate::fleet::map::poll);
    press(&mut rt, "fleet-tabs-Map");
    press(&mut rt, "map-node-m-studio");
    for _ in 0..45 {
        rt.frame(1. / 60.);
    }
    press(&mut rt, "machine-actions-studio");
    press(&mut rt, "rename-studio");
    assert_eq!(
        text(&rt, "rename-host").as_deref(),
        Some("The machine’s hostname stays studio.")
    );
    press(&mut rt, "rename-field-studio");
    let select_all = KeyEvent {
        key: Key::Command('a'),
        mods: Mods {
            cmd: true,
            ..Default::default()
        },
    };
    rt.key(select_all.clone());
    rt.paste("x".repeat(256));
    key(&mut rt, Key::Enter);
    assert!(element(&rt, "rename-error").is_some());
    assert!(recorder.sent.lock().unwrap().is_empty());
    rt.key(select_all);
    rt.paste("Studio Linux");
    key(&mut rt, Key::Enter);
    assert_eq!(
        last(&recorder),
        Command::Machine(machine::Command::Rename {
            machine: "studio".into(),
            name: "Studio Linux".into(),
        })
    );
    assert!(rt.find("rename-field-studio").is_none());
}

#[test]
fn a_new_thread_on_a_project_held_by_several_machines_asks_where_and_remembers() {
    let (mut rt, recorder) = runtime(|s| {
        scenes::picker(s);
        s.close_picker();
    });
    press(&mut rt, "new-thread-p-site");
    assert!(rt.find("place-dialog").is_some());
    assert!(rt.find("place-studio").is_some(), "studio can clone website");
    assert!(!super::picker::machines(&rt.state, &"p-site".into()).contains(&"studio".into()));
    assert!(recorder.sent.lock().unwrap().is_empty());
    // studio was last time's choice and is highlighted; pi is offline and can't be picked.
    rt.click("place-pi");
    rt.frame(1.0 / 60.0);
    assert!(
        recorder.sent.lock().unwrap().is_empty(),
        "an offline machine is not a choice"
    );
    rt.update(|s, _| s.store.fleet.as_mut().unwrap().machines.reverse());
    key(&mut rt, Key::Enter);
    let create = |on| {
        Command::Placement(placement::Command::ThreadCreate {
            project: "p-site".into(),
            title: None,
            model: None,
            workspace: Default::default(),
            on,
        })
    };
    assert_eq!(
        last(&recorder),
        create(Place::Machine {
            machine: "studio".into()
        })
    );
    assert!(rt.find("preparing-checkout").is_some());
    press(&mut rt, "rail-machines");
    press(&mut rt, "fleet-tabs-Machines");
    press(&mut rt, "manage-studio");
    assert_eq!(
        text(&rt, "machine-preparing-studio").as_deref(),
        Some("Preparing acme/website")
    );
    assert_eq!(
        text(&rt, "machine-repos-this-mac").as_deref(),
        Some("acme/website")
    );
    rt.update(|s, _| {
        let mut fleet = scenes::fleet();
        fleet.machines[0].host.as_mut().unwrap().roles.cordon = true;
        scenes::with_fleet(s, fleet);
        assert_eq!(
            super::picker::targets(s, &"p-site".into()),
            vec![ftll_protocol::MachineId::from("pi")]
        );
        s.apply(Update::Failed {
            request: s.opening().unwrap(),
            command: None,
            error: RpcError::new(ftll_protocol::ErrorCode::BadRequest, "offline"),
        });
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.find("machine-preparing-studio").is_none());
    rt.update(|s, _| scenes::with_fleet(s, scenes::fleet()));
    rt.frame(1.0 / 60.0);
    // Auto stays the plain command. A single available machine needs no picker.
    press(&mut rt, "new-thread-p-site");
    press(&mut rt, "place-auto");
    assert!(matches!(last(&recorder), Command::ThreadCreate { .. }));
    press(&mut rt, "new-thread-p-ftll");
    assert!(rt.find("place-dialog").is_none());
    assert!(matches!(last(&recorder), Command::ThreadCreate { .. }));

    rt.update(|s, _| {
        let mut fleet = scenes::fleet();
        fleet.machines.truncate(1);
        fleet.machines[0].host.as_mut().unwrap().roles.thread_slots = Some(1);
        scenes::with_fleet(s, fleet);
    });
    press(&mut rt, "new-thread-p-site");
    assert!(rt.find("place-dialog").is_some());
    key(&mut rt, Key::Enter);
    assert_eq!(
        last(&recorder),
        create(Place::Machine {
            machine: "this-mac".into()
        })
    );
}

// Self-update (U6)
/// A machine on another build than the commander's offers Update, which asks the commander to
/// hand it its build; it says Updating until it is back online after restarting.
#[test]
fn a_machine_on_another_build_updates_and_says_so_until_it_is_back() {
    // Tall enough for the studio tile's last row ("Install OpenCode") under its facts.
    let (mut rt, recorder) = runtime_sized(scenes::update, (1180.0, 1000.0));
    assert!(
        rt.find("update-studio").is_some() && rt.find("update-this-mac").is_none(),
        "only cards that are behind"
    );
    assert!(rt.find("machine-build-studio").is_some() && rt.find("machine-build-this-mac").is_none());
    press(&mut rt, "update-studio");
    assert_eq!(
        last(&recorder),
        Command::Update(ftll_protocol::update::Command::Machine {
            machine: "studio".into()
        })
    );
    assert_eq!(label(&rt, "update-studio").as_deref(), Some("Updating"));
    // Its OpenCode isn't one FTLL speaks: it offers the supported one.
    press(&mut rt, "opencode-studio");
    assert_eq!(
        last(&recorder),
        Command::Update(ftll_protocol::update::Command::Opencode {
            machine: "studio".into(),
            version: "2.4.6".into()
        })
    );
    assert!(
        rt.find("opencode-this-mac").is_none(),
        "a supported one offers nothing"
    );
    // It restarts (offline), then comes back on the commander's build.
    let mut fleet = scenes::fleet();
    fleet.software = Some("ftll 0.1.0 (build 4f2a9c1e7b03)".into());
    for m in &mut fleet.machines {
        m.machine.software = "ftll 0.1.0 (build 91d0e6a2c5f8)".into();
        if m.machine.name == "studio" {
            m.machine.status = ftll_protocol::machine::MachineStatus::Offline;
        }
    }
    let offline = fleet.clone();
    rt.update(move |s: &mut State, _| scenes::with_fleet(s, offline));
    rt.frame(2.0 / 60.0);
    assert_eq!(label(&rt, "update-studio").as_deref(), Some("Updating"));
    for m in &mut fleet.machines {
        if m.machine.name == "studio" {
            m.machine.status = ftll_protocol::machine::MachineStatus::Online;
            m.machine.software = "ftll 0.1.0 (build 4f2a9c1e7b03)".into();
        }
    }
    rt.update(move |s: &mut State, _| scenes::with_fleet(s, fleet));
    rt.frame(3.0 / 60.0);
    assert!(rt.find("update-studio").is_none(), "on the construct's build");
    assert!(rt.state.machines.updating.is_empty());
}

#[test]
fn overview_counts_live_work_and_updates_only_online_mismatches() {
    let (mut rt, recorder) = runtime(crate::fleet::scenes::machines);
    rt.set_system_reduced_motion(true);
    press(&mut rt, "fleet-overview");
    assert_eq!(text(&rt, "overview-builds").as_deref(), Some("2"));
    assert_eq!(text(&rt, "overview-devices").as_deref(), Some("2"));
    rt.update(|s, _| {
        scenes::versions(s);
        s.show_fleet_overview();
        s.store.fleet.as_mut().unwrap().machines[1].machine.load = None;
    });
    rt.frame(0.);
    assert_eq!(text(&rt, "overview-threads").as_deref(), Some("–"));
    recorder.sent.lock().unwrap().clear();
    press(&mut rt, "show-updates");
    let top = element(&rt, "fleet-updates").unwrap().rect;
    rt.frame(0.25);
    assert_eq!(top, element(&rt, "fleet-updates").unwrap().rect);
    assert_eq!(text(&rt, "build-status-this-mac").as_deref(), Some("Current"));
    assert_eq!(text(&rt, "build-status-pi").as_deref(), Some("Offline"));
    assert_eq!(label(&rt, "update-all").as_deref(), Some("Update both"));
    press(&mut rt, "update-all");
    assert_eq!(
        *recorder.sent.lock().unwrap(),
        ["studio", "forge"]
            .map(|id| Command::Update(ftll_protocol::update::Command::Machine { machine: id.into() }))
    );
    assert!(element(&rt, "update-all").is_none());
    press(&mut rt, "update-pi");
    assert_eq!(
        recorder.sent.lock().unwrap().len(),
        2,
        "offline machines stay disabled"
    );
    assert_eq!(label(&rt, "update-forge").as_deref(), Some("Updating"));
    press(&mut rt, "fleet-overview");
    rt.update(|s, _| s.store.fleet.as_mut().unwrap().admin = false);
    rt.frame(0.);
    assert!(element(&rt, "pair-machine").is_none() && element(&rt, "show-updates").is_none());
}

// Host picker (U6)
/// An empty thread's machine is a picker in its composer: picking another starts the thread there,
/// then deletes the empty one; an offline machine isn't a choice, and a thread with a message
/// can't move.
#[test]
fn a_new_thread_moves_to_the_machine_picked_in_its_composer() {
    let (mut rt, recorder) = runtime(|s| {
        scenes::host_picker(s);
        s.machines.host_menu = false;
    });
    assert_eq!(
        label(&rt, "host-chip").as_deref(),
        Some("Runs on Iris, placed on Any machine"),
        "the construct's pick unless the project pins a machine"
    );
    press(&mut rt, "host-chip");
    rt.click("host-pi");
    rt.frame(1.0 / 60.0);
    assert!(recorder.sent.lock().unwrap().is_empty(), "pi is offline");
    press(&mut rt, "host-studio");
    assert_eq!(
        last(&recorder),
        Command::Placement(placement::Command::ThreadCreate {
            project: "p-site".into(),
            title: None,
            model: None,
            workspace: Default::default(),
            on: Place::Machine {
                machine: "studio".into()
            },
        })
    );
    let request = ftll_protocol::RequestId(format!("r{}", recorder.sent.lock().unwrap().len()));
    let mut moved = crate::scenes::thread(
        "t-moved",
        "p-site",
        "New thread",
        ftll_protocol::ThreadStatus::Idle,
    );
    moved.machine = Some("studio".into());
    rt.update(move |s: &mut State, _| {
        s.apply(ftll_client::Update::Replied {
            request,
            reply: ftll_protocol::Reply::Thread { thread: moved },
        })
    });
    rt.frame(2.0 / 60.0);
    assert_eq!(
        last(&recorder),
        Command::ThreadDelete {
            thread: "t-new".into()
        },
        "the empty one goes once the new one exists"
    );
    assert_eq!(rt.state.selected.as_ref().map(|t| t.as_str()), Some("t-moved"));
    let (rt, _) = runtime(scenes::offline_thread);
    assert!(rt.find("host-chip").is_none(), "a thread with messages stays");
}

#[test]
fn a_thread_whose_machine_is_offline_waits_for_it_and_move_waits_for_transfer() {
    let (mut rt, recorder) = runtime(scenes::offline_thread);
    assert!(rt.find("machine-offline").is_some(), "the strip says pi is away");
    assert_eq!(
        label(&rt, "composer-machine").as_deref(),
        Some("Runs on pi, offline")
    );
    assert!(rt.find("move-thread").is_some(), "Move is shown");
    press(&mut rt, "move-thread");
    assert!(rt.find("move-to-this-mac").is_some());
    key(&mut rt, Key::Enter);
    assert!(
        rt.find("move-dialog").is_some(),
        "the offline source cannot export yet"
    );
    assert!(recorder.sent.lock().unwrap().is_empty() && recorder.resent.lock().unwrap().is_empty());
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.composer.draft.text, "Ship it once you're back");

    // Sending (the composer's own path) goes to wait, never fails first.
    rt.update(|s: &mut State, _| s.send_message());
    rt.frame(1.0 / 60.0);
    let resent = recorder.resent.lock().unwrap().clone();
    assert_eq!(resent.len(), 1);
    assert!(matches!(&resent[0].1, Command::MessageSend { text, .. } if text == "Ship it once you're back"));
    assert_eq!(
        resent[0].2,
        Delivery::WhenOnline {
            ttl: crate::offline::WAIT
        }
    );
    assert!(recorder.sent.lock().unwrap().is_empty());

    // Back online: the strip goes and sends go straight.
    let mut fleet = scenes::fleet();
    for m in &mut fleet.machines {
        m.machine.status = MachineStatus::Online;
    }
    rt.update(move |s: &mut State, _| scenes::with_fleet(s, fleet));
    rt.frame(1.0 / 60.0);
    assert!(rt.find("machine-offline").is_none());
}

#[test]
fn connecting_checks_the_link_then_pairs_and_only_the_latest_attempt_counts() {
    let (mut rt, _) = runtime(scenes::screen);
    let joins = Arc::new(Joins::default());
    rt.state.machines.connector = Some(joins.clone());
    press(&mut rt, "connect-commander");
    rt.click("connect-link");
    rt.paste("ftll://10.0.0.2:7420");
    rt.frame(1.0 / 60.0);
    press(&mut rt, "connect-go");
    assert!(
        rt.find("connect-error").is_some(),
        "a link with no code says so at once"
    );
    assert!(joins.0.lock().unwrap().is_empty());

    let link = "ftll://10.0.0.2:7420/#aaaqeayeaudaocajbifqydiob4.a4dqobyha4dqobyha4dqobyha4dqobyha4dqobyha4dqobyha4dq".to_owned();
    press(&mut rt, "connect-cancel");
    press(&mut rt, "connect-commander");
    rt.click("connect-link");
    rt.paste(&link);
    rt.frame(1.0 / 60.0);
    press(&mut rt, "connect-go");
    assert_eq!(*joins.0.lock().unwrap(), [(link.clone(), 1)]);
    rt.update(|s: &mut State, _| s.joined(0, Ok("stale".into())));
    assert!(
        rt.state.machines.connect.is_some(),
        "an older attempt's answer is dropped"
    );
    rt.update(|s: &mut State, _| s.joined(1, Err("The pairing code was already used.".into())));
    rt.frame(1.0 / 60.0);
    assert!(rt.find("connect-error").is_some());
    press(&mut rt, "connect-go");
    rt.update(|s: &mut State, _| s.joined(2, Ok("hq".into())));
    assert!(rt.state.machines.connect.is_none());
    assert_eq!(
        rt.state.notice.as_deref(),
        Some("Connected to your construct on hq.")
    );
}

// SSH bootstrap (P2)
/// The add-over-SSH sheet: a typed host, the install toggle, Return to add, the commander's steps
/// as they arrive, a failure that says what to fix, Return to try again, a refusal back in the
/// form, and Escape to close.
#[test]
fn adding_over_ssh_follows_the_commanders_steps_and_a_failure_says_what_to_fix() {
    use ftll_protocol::machine::{SshFailure, SshJob, SshLine, SshProblem, SshStep, StepState};

    let (mut rt, recorder) = runtime(scenes::screen);
    press(&mut rt, "add-ssh");
    assert!(rt.find("ssh-dialog").is_some());
    // A target `ssh` would read as an option says so at once, and nothing goes.
    rt.click("ssh-target");
    rt.paste("-oProxyCommand=sh");
    rt.frame(1.0 / 60.0);
    key(&mut rt, Key::Enter);
    let sheet = rt.state.machines.ssh.as_ref().unwrap();
    assert!(
        sheet.error.as_deref().is_some_and(|e| e.contains("dash")),
        "{:?} {:?}",
        sheet.target.text,
        sheet.error
    );
    assert!(rt.find("ssh-error").is_some());
    assert!(recorder.sent.lock().unwrap().is_empty());

    rt.update(|s: &mut State, _| s.machines.ssh.as_mut().unwrap().target = TextEdit::default());
    rt.frame(1.0 / 60.0);
    rt.click("ssh-target");
    rt.paste("dan@forge.lan");
    rt.frame(1.0 / 60.0);
    press(&mut rt, "ssh-copy");
    press(&mut rt, "ssh-install");
    assert!(text(&rt, "ssh-install-detail").is_some_and(|d| d.contains("dials back on its own")));
    key(&mut rt, Key::Enter);
    assert_eq!(
        last(&recorder),
        Command::Machine(machine::Command::SshAdd(machine::SshAdd {
            target: "dan@forge.lan".into(),
            install: true,
            no_copy: true,
            name: None,
            dir: None,
        }))
    );
    assert!(rt.find("ssh-steps").is_some(), "the steps replace the form");

    // The commander's steps arrive in the fleet.
    let job = |steps: Vec<SshLine>, failure: Option<SshFailure>| SshJob {
        target: "dan@forge.lan".into(),
        install: true,
        no_copy: true,
        steps,
        machine: Some("forge".into()),
        done: failure.is_some(),
        failure,
        started: 1,
    };
    let line = |step, state, text: &str| SshLine {
        step,
        state,
        text: text.into(),
        transfer: None,
    };
    let arrive = |rt: &mut Runtime<State>, job: SshJob| {
        let mut fleet = scenes::fleet();
        fleet.ssh = vec![job];
        rt.update(move |s: &mut State, _| scenes::with_fleet(s, fleet));
        rt.frame(1.0 / 60.0);
    };
    arrive(
        &mut rt,
        job(
            vec![
                line(
                    SshStep::Reach,
                    StepState::Done,
                    "Reached forge.lan, which runs Linux x86_64",
                ),
                line(SshStep::Copy, StepState::Running, "Checking the ftll on forge"),
            ],
            None,
        ),
    );
    assert!(rt.find("ssh-step-1").is_some());
    assert_eq!(text(&rt, "ssh-head").as_deref(), Some("Adding dan@forge.lan"));
    arrive(
        &mut rt,
        job(
            vec![line(SshStep::Reach, StepState::Failed, "Reaching dan@forge.lan")],
            Some(SshFailure {
                problem: SshProblem::AuthRefused,
                message: "forge.lan refused the login.".into(),
                fix: "Check that this works in a terminal:".into(),
                run: vec!["ssh dan@forge.lan".into()],
                said: Some("Permission denied (publickey).".into()),
            }),
        ),
    );
    assert_eq!(text(&rt, "ssh-problem").as_deref(), Some("SSH login refused"));
    assert_eq!(text(&rt, "ssh-destination").as_deref(), Some("dan@forge.lan"));
    press(&mut rt, "ssh-details");
    assert!(text(&rt, "ssh-fix").is_some_and(|f| f.contains("works in a terminal")));
    assert!(
        rt.find("ssh-run").is_some(),
        "the command to run, on a line of its own"
    );
    assert!(rt.find("ssh-said").is_some());

    // Return edits first. A second Return retries without reusing the stale job.
    key(&mut rt, Key::Enter);
    assert_eq!(recorder.sent.lock().unwrap().len(), 1);
    let sheet = rt.state.machines.ssh.as_ref().unwrap();
    assert!(sheet.install && sheet.no_copy);
    assert_eq!(sheet.target.text, "dan@forge.lan");
    key(&mut rt, Key::Enter);
    assert_eq!(recorder.sent.lock().unwrap().len(), 2);
    assert!(matches!(
        last(&recorder),
        Command::Machine(machine::Command::SshAdd(machine::SshAdd {
            install: true,
            no_copy: true,
            ..
        }))
    ));
    assert!(
        rt.find("ssh-failure").is_none(),
        "the earlier failure is not shown for this try"
    );
    // The commander refuses this one: back to the form, saying why.
    let request: RequestId = "r2".into();
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Failed {
            request,
            command: None,
            error: RpcError::new(
                ftll_protocol::ErrorCode::Forbidden,
                "This device may not add machines.",
            ),
        })
    });
    rt.frame(1.0 / 60.0);
    let error = rt
        .state
        .machines
        .ssh
        .as_ref()
        .and_then(|sheet| sheet.error.clone());
    assert!(error.is_some_and(|e| e.contains("may not add machines")));
    assert!(rt.find("ssh-error").is_some());
    assert!(rt.find("ssh-target").is_some());
    key(&mut rt, Key::Escape);
    assert!(rt.find("ssh-dialog").is_none());
}

#[test]
fn the_joined_sheet_tracks_latency_and_disconnects_until_dismissed() {
    let (mut rt, recorder) = runtime_sized(scenes::ssh_joined, (1180., 760.));
    assert_eq!(
        text(&rt, "ssh-status").as_deref(),
        Some("Satellite online · 6 ms")
    );
    rt.set_system_reduced_motion(true);
    rt.update(|s: &mut State, _| {
        let mut fleet = s.store.fleet.clone().unwrap();
        let forge = fleet
            .machines
            .iter_mut()
            .find(|m| m.machine.id.as_str() == "forge")
            .unwrap();
        forge.machine.status = MachineStatus::Offline;
        forge.machine.route = None;
        scenes::with_fleet(s, fleet);
    });
    rt.frame(0.);
    assert_eq!(text(&rt, "ssh-status").as_deref(), Some("Satellite offline"));
    key(&mut rt, Key::Enter);
    assert!(element(&rt, "ssh-dialog").is_none());
    assert!(recorder.sent.lock().unwrap().is_empty());
}

/// S5: a machine whose history went backwards says so, and Mirror again asks first, then sends
/// `machine.remirror` for it; Cancel sends nothing.
#[test]
fn a_diverged_machine_is_mirrored_again_only_once_confirmed() {
    let (mut rt, recorder) = runtime(crate::machines::scenes::diverged);
    assert!(
        text(&rt, "machine-diverged-studio").is_some_and(|t| t.contains("history went backwards")),
        "the tile says what happened"
    );
    press(&mut rt, "machine-details-studio");
    assert!(text(&rt, "machine-divergence-studio").is_some_and(|reason| reason.contains("3,960")));
    let sent = recorder.sent.lock().unwrap().len();
    press(&mut rt, "machine-actions-studio");
    press(&mut rt, "remirror-studio");
    press(&mut rt, "remirror-cancel");
    assert_eq!(
        recorder.sent.lock().unwrap().len(),
        sent,
        "cancelled: nothing went"
    );
    press(&mut rt, "machine-actions-studio");
    press(&mut rt, "remirror-studio");
    rt.update(|s, _| scenes::with_fleet(s, scenes::fleet()));
    rt.frame(0.);
    assert!(
        element(&rt, "remirror-dialog").is_none(),
        "another client resolved it"
    );
    assert_eq!(recorder.sent.lock().unwrap().len(), sent);
    rt.update(|s, _| scenes::diverged(s));
    rt.frame(0.);
    press(&mut rt, "machine-actions-studio");
    press(&mut rt, "remirror-studio");
    press(&mut rt, "remirror-yes");
    assert_eq!(
        last(&recorder),
        Command::Machine(machine::Command::Remirror {
            machine: "studio".into()
        })
    );
    assert!(rt.find("remirror-dialog").is_none());
}

// Roles (O2)

#[derive(Default)]
struct Lan(Mutex<Vec<String>>);

impl super::Connector for Lan {
    fn join(&self, _: String, _: u64) {}

    fn go_local(&self) {}

    fn remote(&self) -> Option<String> {
        None
    }

    fn commander(&self) {}

    fn browse(&self, on: bool) {
        self.0.lock().unwrap().push(format!("browse {on}"));
    }

    fn ask(&self, nearby: ftll_client::Nearby, attempt: u64) {
        self.0
            .lock()
            .unwrap()
            .push(format!("ask {} {attempt}", nearby.name));
    }

    fn stop_ask(&self) {
        self.0.lock().unwrap().push("stop".into());
    }

    fn keep_running(&self) {}

    fn survey(&self) {}

    fn remove_from_mac(&self, _: ftll_client::this_mac::Footprint, _: ftll_client::this_mac::Removal) {}

    fn become_client(&self, _: ftll_client::this_mac::Footprint) {}

    fn disconnect(&self) {}

    fn remote_key(&self) -> Option<String> {
        None
    }
}

/// The connect dialog looks on the LAN while it is open: a commander found is one press from
/// asking, the six words show once it answers, and esc stops both the ask and the looking.
#[test]
fn a_commander_on_the_lan_is_one_press_from_asking() {
    let lan = Arc::new(Lan::default());
    let connector = lan.clone();
    let (mut rt, _) = runtime(scenes::screen);
    rt.update(move |s: &mut State, _| {
        s.machines.connector = Some(connector);
        s.open_connect();
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.find("connect-nearby-none").is_some());
    let mut iris = ftll_client::Nearby::sample(3, "Iris", "macos", "192.168.1.20:7421".parse().unwrap());
    iris.discovery_time = Some(std::time::Duration::from_millis(4));
    let id = iris.id;
    rt.update(|s: &mut State, _| s.nearby_seen(ftll_client::Seen::Found(iris.clone())));
    rt.frame(1.0 / 60.0);
    rt.settle_all();
    assert_eq!(
        text(&rt, &format!("connect-lan-{id}")).as_deref(),
        Some("LAN · 4 ms")
    );
    press(&mut rt, &format!("connect-join-{id}"));
    rt.update(|s: &mut State, _| s.asked_phrase(1, "copper lantern orbit velvet harbor quiet".into()));
    rt.frame(1.0 / 60.0);
    assert!(rt.find("connect-phrase").is_some(), "the words to compare");
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.machines.connect.is_none());
    assert_eq!(
        *lan.0.lock().unwrap(),
        ["browse true", "ask Iris 1", "browse false", "stop"]
    );

    rt.set_system_reduced_motion(true);
    rt.frame(0.);
    press(&mut rt, "connect-commander");
    let mut other = ftll_client::Nearby::sample(9, "Iris", "linux", "192.168.1.31:7421".parse().unwrap());
    let second = other.id;
    rt.update(|s: &mut State, _| {
        s.nearby_seen(ftll_client::Seen::Found(iris.clone()));
        s.nearby_seen(ftll_client::Seen::Found(other.clone()));
    });
    rt.frame(0.);
    press(&mut rt, &format!("connect-node-{second}"));
    rt.update(|s: &mut State, _| {
        s.nearby_seen(ftll_client::Seen::Gone(id));
        s.nearby_seen(ftll_client::Seen::Gone(second));
        s.nearby_seen(ftll_client::Seen::Found(iris));
    });
    rt.frame(0.);
    key(&mut rt, Key::Enter);
    assert!(
        rt.find("connect-link").is_some(),
        "a namesake cannot take the request"
    );
    other.name = "studio".into();
    rt.update(|s: &mut State, _| s.nearby_seen(ftll_client::Seen::Found(other)));
    rt.frame(0.);
    press(&mut rt, &format!("connect-join-{second}"));
    rt.update(|s: &mut State, _| {
        s.joined(1, Ok("stale".into()));
        s.asked_phrase(2, "poppy coral river pine opal moss".into());
    });
    rt.frame(0.);
    press(&mut rt, "connect-hide");
    assert!(!rt.state.machines_dialog() && !super::asking_live(&rt.state));
    assert_eq!(
        label(&rt, "connect-commander").as_deref(),
        Some("Waiting for studio…")
    );
    press(&mut rt, "add-ssh");
    key(&mut rt, Key::Escape);
    press(&mut rt, "connect-commander");
    assert_eq!(
        label(&rt, "connect-phrase").as_deref(),
        Some("poppy coral river pine opal moss")
    );
    key(&mut rt, Key::Enter);
    rt.update(|s: &mut State, _| s.joined(2, Err("Request timed out.".into())));
    rt.frame(0.);
    assert_eq!(
        label(&rt, "connect-commander").as_deref(),
        Some("Review request to studio…")
    );
    press(&mut rt, "connect-commander");
    assert!(rt.find("connect-error").is_some());
    press(&mut rt, "connect-ask-again");
    press(&mut rt, "connect-stop");
    assert!(rt.find("connect-link").is_some());
    assert_eq!(
        &lan.0.lock().unwrap()[4..],
        [
            "browse true",
            "ask studio 2",
            "browse false",
            "browse true",
            "browse false",
            "browse true",
            "ask studio 3",
            "stop"
        ]
    );
}

/// Fleet roles (F1): the Pair sheet's presets. A build and simulator machine's link asks for
/// builds, devices and 3D and no threads; Custom shows a switch per role, and each switch asks for
/// a new link with that role turned over.
#[test]
fn the_pair_sheet_offers_presets_and_custom_roles_each_with_its_own_link() {
    let (mut rt, recorder) = runtime(crate::scenes::states::machines_loading);
    rt.update(|s, _| crate::scenes::states::home_machine(s));
    rt.frame(0.);
    rt.settle_all();
    press(&mut rt, "pair-machine");
    let link = "ftll://local/#example";
    reply(
        &mut rt,
        "r1",
        Reply::Pairing {
            pairing: machine::Pairing {
                role: Role::Satellite,
                link: link.into(),
                scopes: Vec::new(),
                expires: crate::scenes::SCENE_EPOCH + 5 * 3_600_000,
                fingerprint: String::new(),
                warning: Some("Loopback only".into()),
            },
        },
    );
    assert!(rt.find("pair-warning").is_some());
    press(&mut rt, "pair-command");
    assert_eq!(
        rt.take_copy_request().as_deref(),
        Some("ftll join 'ftll://local/#example'")
    );
    press(&mut rt, "pair-copy");
    assert_eq!(rt.take_copy_request().as_deref(), Some(link));
    press(&mut rt, "pair-options");
    let fleet = |recorder: &Recorder| match last(recorder) {
        Command::Machine(machine::Command::DevicePair { fleet, .. }) => fleet,
        other => panic!("{other:?}"),
    };
    assert!(
        rt.find("pair-duty-threads").is_none(),
        "presets hide the switches"
    );
    press(&mut rt, "pair-preset-Build & simulator");
    assert_eq!(
        fleet(&recorder),
        Some(vec![Duty::Builds, Duty::Devices, Duty::ThreeD])
    );
    assert!(
        text(&rt, "pair-roles-words").is_some_and(|w| w.starts_with("Runs no threads")),
        "{:?}",
        text(&rt, "pair-roles-words")
    );
    press(&mut rt, "pair-preset-Custom");
    press(&mut rt, "pair-duty-threads");
    assert_eq!(
        fleet(&recorder),
        Some(vec![Duty::Threads, Duty::Builds, Duty::Devices, Duty::ThreeD])
    );
    press(&mut rt, "pair-duty-devices");
    assert_eq!(
        fleet(&recorder),
        Some(vec![Duty::Threads, Duty::Builds, Duty::ThreeD])
    );
    // An app's link carries no roles, and the sheet shows none.
    press(&mut rt, "pair-role-App");
    assert_eq!(fleet(&recorder), None);
    assert!(rt.find("pair-roles").is_none());
}

/// O2: on a client, the commander's own machine is a machine that runs threads: Machines counts
/// it, says the commander runs threads itself, and never calls it "this machine".
#[test]
fn a_client_sees_the_commanders_own_machine_as_one_that_runs_threads() {
    let (rt, _) = runtime(|s| {
        scenes::client(s);
        // Two linked apps can use the same name.
        for app in &mut s.store.fleet.as_mut().unwrap().devices {
            app.name = "MacBook".into();
        }
    });
    assert_eq!(
        text(&rt, "app-status-dev_laptop").as_deref(),
        Some("this app (you)")
    );
    assert_eq!(text(&rt, "app-status-dev_tablet").as_deref(), Some("Linked now"));
    let texts: Vec<String> = rt.elements().iter().filter_map(|e| e.text.clone()).collect();
    for said in [
        "Connected to your construct on Iris",
        "Iris stores your projects and threads. It also runs threads.",
        "1 machine · Iris runs your threads",
        "The machine running your construct",
        "construct",
    ] {
        assert!(texts.iter().any(|t| t.contains(said)), "{said:?} in {texts:?}");
    }
    for never in [
        "No other machines yet",
        "No machines to run threads",
        "On this machine",
    ] {
        assert!(!texts.iter().any(|t| t == never), "{never:?} on a client");
    }
}

/// O2: when the only machine has threads turned off, Machines says nothing can run and turns
/// them back on in one press, on that machine.
#[test]
fn a_fleet_with_no_runner_offers_to_turn_threads_on() {
    let (mut rt, recorder) = runtime(|s| {
        scenes::client(s);
        let mut fleet = s.store.fleet.clone().unwrap();
        fleet.admin = true;
        for m in &mut fleet.machines {
            if let Some(host) = &mut m.host {
                host.roles.threads = false;
            }
        }
        scenes::with_fleet(s, fleet);
    });
    assert!(
        text(&rt, "machines-count").is_some_and(|c| c.contains("nothing can run threads yet")),
        "{:?}",
        text(&rt, "machines-count")
    );
    press(&mut rt, "turn-on-threads");
    let sent = recorder.sent.lock().unwrap();
    assert!(
        sent.iter().any(|c| matches!(
            c,
            Command::Settings(ftll_protocol::settings::Command::Set { key, level: ftll_protocol::settings::Level::Machine { machine }, value: Some(serde_json::Value::Bool(true)), .. })
                if key == ftll_protocol::fleet::THREADS && machine.as_str() == "this-mac"
        )),
        "{sent:?}"
    );
}
