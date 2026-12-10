//! The Machines screen and its pieces, driven as a person would: the rail opens it, buttons
//! send the commander's commands, answers fill the dialogs, and stale answers change nothing.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Update};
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
}

fn runtime(scene: fn(&mut State)) -> (Runtime<State>, Arc<Recorder>) {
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
fn text(rt: &Runtime<State>, key: &str) -> Option<String> {
    element(rt, key).and_then(|e| e.text)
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
        text(&rt, "machines-fact").as_deref(),
        Some("2 of 3 machines online")
    );
    assert_eq!(
        text(&rt, "machine-route-studio").as_deref(),
        Some("Relayed through n0")
    );
    assert_eq!(
        text(&rt, "machine-backend-studio").as_deref(),
        Some("OpenCode 2.4.6")
    );
    assert_eq!(
        text(&rt, "machine-config-studio").as_deref(),
        Some("Loadout revision 7 pending")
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
        rt.find("revoke-this-mac").is_none(),
        "home has no device to revoke"
    );
    assert!(
        rt.find("pending-dev_build").is_some(),
        "the machine asking to join waits on top"
    );

    // Opening a thread leaves the screen.
    rt.update(|s: &mut State, _| s.select("t-copy".into()));
    rt.frame(1.0 / 60.0);
    assert!(rt.find("machines").is_none());
}

#[test]
fn pairing_shows_the_commanders_link_and_drops_a_stale_answer() {
    let (mut rt, recorder) = runtime(scenes::screen);
    press(&mut rt, "pair-machine");
    assert_eq!(
        last(&recorder),
        Command::Machine(machine::Command::DevicePair {
            role: Role::Satellite,
            scopes: Vec::new(),
            ttl_secs: None,
            host: None,
            transport: None,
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
    assert!(rt.find("pairing-qr").is_some(), "the link as a QR code");
    assert_eq!(label(&rt, "pairing-link").as_deref(), Some(new));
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
    press(&mut rt, "rename-studio");
    assert!(rt.find("rename-field-studio").is_some());
    press(&mut rt, "rename-save-studio");
    assert!(
        recorder.sent.lock().unwrap().is_empty(),
        "the same name goes nowhere"
    );

    press(&mut rt, "rename-studio");
    rt.update(|s: &mut State, _| {
        s.machines.rename.as_mut().unwrap().1 = TextEdit::new("Studio Linux");
    });
    rt.frame(1.0 / 60.0);
    press(&mut rt, "rename-save-studio");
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
    assert!(rt.find("place-dialog").is_some(), "three machines hold website");
    assert!(recorder.sent.lock().unwrap().is_empty());
    // studio was last time's choice and is highlighted; pi is offline and can't be picked.
    rt.click("place-pi");
    rt.frame(1.0 / 60.0);
    assert!(
        recorder.sent.lock().unwrap().is_empty(),
        "an offline machine is not a choice"
    );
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
    // Auto stays the plain command; a project on one machine never asks.
    press(&mut rt, "new-thread-p-site");
    press(&mut rt, "place-auto");
    assert!(matches!(last(&recorder), Command::ThreadCreate { .. }));
    press(&mut rt, "new-thread-p-ftll");
    assert!(rt.find("place-dialog").is_none());
    assert!(matches!(last(&recorder), Command::ThreadCreate { .. }));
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
    rt.click("move-thread");
    rt.frame(1.0 / 60.0);
    assert!(recorder.sent.lock().unwrap().is_empty() && recorder.resent.lock().unwrap().is_empty());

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
    rt.update(|s: &mut State, _| {
        s.machines.connect.as_mut().unwrap().link = TextEdit::new("ftll://10.0.0.2:7420");
    });
    rt.frame(1.0 / 60.0);
    press(&mut rt, "connect-go");
    assert!(
        rt.find("connect-error").is_some(),
        "a link with no code says so at once"
    );
    assert!(joins.0.lock().unwrap().is_empty());

    let link = "ftll://10.0.0.2:7420/#aaaqeayeaudaocajbifqydiob4.a4dqobyha4dqobyha4dqobyha4dqobyha4dqobyha4dqobyha4dq".to_owned();
    rt.update(|s: &mut State, _| {
        s.machines.connect.as_mut().unwrap().link = TextEdit::new(link.clone());
    });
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
    assert_eq!(rt.state.notice.as_deref(), Some("Connected to the commander hq."));
}
