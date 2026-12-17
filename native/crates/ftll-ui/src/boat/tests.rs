//! Boat's card and section, driven as a person would: the key is typed into a secure field, sent
//! once and wiped; a refused key says why; every act is confirmed with what happens to running
//! work before its command goes; the two states read apart; a stale answer changes nothing.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Update};
use ftll_protocol::provision::{After, Command};
use ftll_protocol::{Command as Any, Delivery, Reply, RequestId, RpcError, ThreadId};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use super::scenes;
use crate::app::{self, State};
use crate::view;

#[derive(Default)]
struct Recorder {
    sent: Mutex<Vec<Any>>,
}

impl Outbox for Recorder {
    fn send(&self, command: Any) -> RequestId {
        let mut sent = self.sent.lock().unwrap();
        sent.push(command);
        RequestId(format!("r{}", sent.len()))
    }
    fn resend(&self, _: RequestId, _: Any, _: Delivery) {}
    fn watch(&self, _: ThreadId) {}
    fn unwatch(&self, _: ThreadId) {}
}

fn runtime(scene: fn(&mut State)) -> (Runtime<State>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    scene(&mut state);
    state.outbox = Some(recorder.clone());
    let mut rt = Runtime::new(
        state,
        view,
        // Tall enough for every tile's roles and capabilities (F1) above the Boat rows.
        (1440.0, 2400.0),
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.on_key = Some(app::on_key);
    rt.frame(0.0);
    (rt, recorder)
}

fn key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    rt.frame(1. / 60.);
}

fn press(rt: &mut Runtime<State>, key: &str) {
    assert!(rt.find(key).is_some(), "{key} is on screen");
    rt.click(key);
    rt.frame(1.0 / 60.0);
}

fn shown(rt: &Runtime<State>, key: &str) -> bool {
    rt.elements()
        .into_iter()
        .any(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

/// The words under `key`, or under `key.words` as motion keys words that change.
fn text(rt: &Runtime<State>, key: &str) -> Option<String> {
    rt.elements()
        .into_iter()
        .filter(|e| e.text.is_some() && !e.exiting)
        .find(|e| {
            e.key
                .as_deref()
                .is_some_and(|k| k == key || k.starts_with(&format!("{key}.")))
        })
        .and_then(|e| e.text)
}

fn sent(recorder: &Recorder) -> Vec<Command> {
    recorder
        .sent
        .lock()
        .unwrap()
        .iter()
        .filter_map(|c| match c {
            Any::Provision(c) => Some(c.clone()),
            _ => None,
        })
        .collect()
}

fn fail(rt: &mut Runtime<State>, request: &str, message: &str) {
    let request: RequestId = request.into();
    let error = RpcError::new(ftll_protocol::ErrorCode::BadRequest, message);
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Failed {
            request,
            error,
            command: None,
        })
    });
    rt.frame(1.0 / 60.0);
}

#[test]
fn the_key_goes_once_from_a_secure_field_and_a_refusal_says_why() {
    let (mut rt, recorder) = runtime(scenes::settings_unconnected);
    assert!(shown(&rt, "settings-boat"));
    assert!(shown(&rt, "boat-key"));
    // Connect with nothing typed sends nothing.
    press(&mut rt, "boat-connect");
    assert!(sent(&recorder).is_empty());
    assert!(text(&rt, "boat-settings-error").is_some() || shown(&rt, "boat-settings-error"));

    rt.update(|s: &mut State, _| s.boat.key = rune::TextEdit::new("boat_typed_key_0123456789"));
    rt.frame(1.0 / 60.0);
    press(&mut rt, "boat-connect");
    match sent(&recorder).as_slice() {
        [Command::Connect { provider, key }] => {
            assert_eq!(provider, "boat");
            assert_eq!(key.expose(), "boat_typed_key_0123456789");
        }
        other => panic!("{other:?}"),
    }
    rt.update(|s: &mut State, _| assert!(s.boat.key.text.is_empty(), "the field is wiped as it is sent"));

    fail(&mut rt, "r1", "Boat refused the key: unauthorized.");
    assert!(shown(&rt, "boat-settings-error"));
}

#[test]
fn the_account_counts_provider_states_and_cancelling_discards_the_draft() {
    let (mut rt, recorder) = runtime(scenes::settings);
    // One of the two running machines has an offline satellite.
    assert_eq!(text(&rt, "boat-active").as_deref(), Some("2"));
    assert_eq!(text(&rt, "boat-stopped").as_deref(), Some("1"));
    assert_eq!(text(&rt, "boat-spent").as_deref(), Some("$14.28"));
    press(&mut rt, "boat-limits-toggle");
    assert!(shown(&rt, "boat-limits-how"));
    press(&mut rt, "boat-replace");
    press(&mut rt, "boat-key");
    rt.paste("boat_fixture_draft");
    rt.frame(0.);
    rt.update(|s, _| assert!(!s.boat.key.text.is_empty()));
    key(&mut rt, Key::Escape);
    assert!(!shown(&rt, "boat-replace-sheet"));
    assert!(shown(&rt, "boat-connection"));
    press(&mut rt, "boat-replace");
    key(&mut rt, Key::Enter);
    assert!(shown(&rt, "boat-settings-error"));
    assert!(sent(&recorder).is_empty());
    press(&mut rt, "boat-replace-cancel");
    assert!(!shown(&rt, "boat-settings-error"));
}

#[test]
fn each_act_is_confirmed_with_what_happens_to_running_work() {
    let (mut rt, recorder) = runtime(scenes::screen);
    // Each rented machine shows once: in its fleet tile, the provider readout beside the
    // satellite's own state, which can disagree (running at Boat, its satellite offline).
    assert!(
        shown(&rt, "machine-boat-boat-71be04"),
        "the fleet tile carries the Boat chip"
    );
    assert_eq!(text(&rt, "boat-provider-i2").as_deref(), Some("Running"));
    assert!(
        text(&rt, "machine-load-boat-71be04")
            .unwrap()
            .starts_with("Offline")
    );
    assert!(
        !shown(&rt, "boat-machine-i2"),
        "no second tile in the Boat section"
    );

    let mut changed = scenes::rent();
    changed.machines[0].session_micro_dollars = Some(18_000);
    changed.machines[1].session_micro_dollars = None;
    rt.update(|s, _| scenes::with_rent(s, changed));
    rt.frame(0.);
    press(&mut rt, "boat-list");
    assert_eq!(text(&rt, "boat-session-i1").as_deref(), Some("$0.02"));
    assert_eq!(text(&rt, "boat-session-i2").as_deref(), Some("–"));
    assert_eq!(text(&rt, "boat-ttl-i1").as_deref(), Some("42m"));
    press(&mut rt, "boat-add-open");
    assert!(shown(&rt, "boat-add"));
    key(&mut rt, Key::Escape);
    press(&mut rt, "boat-stop-i1");
    assert!(shown(&rt, "boat-confirming-i1"));
    let mut stopping = scenes::rent();
    stopping.machines[0].op = Some("stop".into());
    rt.update(|s, _| scenes::with_rent(s, stopping));
    rt.frame(0.);
    assert!(!shown(&rt, "boat-do-i1"));
    rt.update(|s, _| scenes::with_rent(s, scenes::rent()));
    rt.frame(0.);
    press(&mut rt, "boat-delete-i3");
    assert!(shown(&rt, "boat-delete-confirm"));
    key(&mut rt, Key::Escape);
    assert!(sent(&recorder).is_empty());
    press(&mut rt, "fleet-overview");
    press(&mut rt, "manage-this-mac");

    // Stop: a confirm first, nothing sent until it is pressed.
    press(&mut rt, "boat-stop-i1");
    assert!(sent(&recorder).is_empty());
    let said = text(&rt, "boat-confirm-i1").unwrap();
    assert!(said.contains("running there end"), "{said}");
    press(&mut rt, "boat-cancel-i1");
    assert!(!shown(&rt, "boat-confirm-i1"));
    assert!(sent(&recorder).is_empty());

    // Drain, confirmed.
    press(&mut rt, "boat-drain-i1");
    press(&mut rt, "boat-do-i1");
    assert_eq!(
        sent(&recorder).last(),
        Some(&Command::Drain {
            id: "i1".into(),
            then: After::Stop
        })
    );

    // The stopped one resumes, or is deleted for good, each confirmed.
    assert!(!shown(&rt, "boat-stop-i3"), "a stopped machine offers no stop");
    press(&mut rt, "boat-delete-i3");
    assert!(text(&rt, "boat-confirm-i3").unwrap().contains("can't be undone"));
    assert!(shown(&rt, "boat-delete-confirm"));
    key(&mut rt, Key::Escape);
    assert!(!shown(&rt, "boat-delete-confirm"));
    assert_eq!(sent(&recorder).len(), 1);
    rt.set_system_reduced_motion(true);
    rt.frame(0.);
    press(&mut rt, "boat-delete-i3");
    let mut changed = scenes::rent();
    changed.machines.iter_mut().find(|m| m.id == "i3").unwrap().op = Some("resume".into());
    rt.update(|s: &mut State, _| scenes::with_rent(s, changed));
    rt.frame(0.);
    assert!(!shown(&rt, "boat-delete-confirm"));
    assert_eq!(sent(&recorder).len(), 1);
    rt.update(|s: &mut State, _| scenes::with_rent(s, scenes::rent()));
    rt.frame(0.);
    press(&mut rt, "boat-delete-i3");
    press(&mut rt, "boat-do-i3");
    assert_eq!(sent(&recorder).last(), Some(&Command::Delete { id: "i3".into() }));
    press(&mut rt, "boat-resume-i3");
    press(&mut rt, "boat-do-i3");
    assert_eq!(sent(&recorder).last(), Some(&Command::Resume { id: "i3".into() }));
    press(&mut rt, "boat-list");
    press(&mut rt, "boat-account-settings");
    assert!(shown(&rt, "boat-connection"));
}

#[test]
fn adding_sends_the_size_auto_stop_and_roles_chosen() {
    let (mut rt, recorder) = runtime(scenes::screen);
    press(&mut rt, "boat-add-open");
    assert!(shown(&rt, "boat-add"));
    rt.set_system_reduced_motion(true);
    rt.frame(0.);
    press(&mut rt, "boat-role-threads");
    press(&mut rt, "boat-add-go");
    assert_eq!(
        sent(&recorder),
        [Command::Add {
            name: Some("boat-4".into()),
            provider: "boat".into(),
            size: "default".into(),
            ttl_secs: Some(3600),
            duties: vec!["threads".into(), "builds".into()],
        }]
    );
    // A refusal (over the running limit) keeps the form and says why.
    fail(
        &mut rt,
        "r1",
        "2 Boat machines are already running, the limit is 2.",
    );
    assert!(shown(&rt, "boat-add"));
    assert!(shown(&rt, "boat-error"));
    // A stale answer for a request this screen never sent changes nothing.
    rt.update(|s: &mut State, _| {
        s.apply(Update::Replied {
            request: "r99".into(),
            reply: Reply::Accepted,
        })
    });
    rt.frame(1.0 / 60.0);
    assert!(shown(&rt, "boat-add"));

    press(&mut rt, "boat-size");
    press(&mut rt, "boat-size-small");
    press(&mut rt, "boat-ttl");
    press(&mut rt, "boat-ttl-7200");
    press(&mut rt, "boat-name");
    rt.paste("-");
    rt.frame(0.);
    key(&mut rt, Key::Enter);
    assert!(text(&rt, "boat-error").unwrap().contains("lowercase"));
    assert_eq!(sent(&recorder).len(), 1);
    press(&mut rt, "boat-name");
    rt.paste("extra");
    rt.frame(0.);
    key(&mut rt, Key::Enter);
    press(&mut rt, "boat-add-go");
    assert_eq!(
        &sent(&recorder)[1..],
        &[Command::Add {
            name: Some("boat-4-extra".into()),
            provider: "boat".into(),
            size: "small".into(),
            ttl_secs: Some(7200),
            duties: vec!["threads".into(), "builds".into()],
        }]
    );
}

#[test]
fn disconnect_asks_first_and_says_what_stays() {
    let (mut rt, recorder) = runtime(scenes::settings);
    press(&mut rt, "boat-disconnect");
    assert!(shown(&rt, "boat-disconnect-confirm"));
    assert!(sent(&recorder).is_empty());
    press(&mut rt, "boat-disconnect-go");
    assert_eq!(
        sent(&recorder).last(),
        Some(&Command::Disconnect {
            provider: "boat".into()
        })
    );
    rt.update(|s: &mut State, _| {
        s.apply(Update::Replied {
            request: "r1".into(),
            reply: Reply::Provision(ftll_protocol::provision::Reply::Disconnected {
                remaining: 3,
                message: "Boat is disconnected. 3 FTLL machines remain at Boat.".into(),
            }),
        })
    });
    rt.frame(1.0 / 60.0);
    assert!(text(&rt, "boat-note").unwrap().contains("3 FTLL machines remain"));
}

#[test]
fn a_machine_still_joining_shows_in_the_boat_section_with_both_states() {
    let (mut rt, recorder) = runtime(scenes::setting_up);
    // No satellite yet, so no fleet tile: its full tile stays in the Boat section.
    assert!(shown(&rt, "boat-machine-i4"));
    assert_eq!(text(&rt, "boat-provider-i4").as_deref(), Some("Running"));
    assert_eq!(
        text(&rt, "boat-health-i4").as_deref(),
        Some("Joining this construct")
    );
    assert!(text(&rt, "boat-op-i4").unwrap().contains("Installing FTLL"));

    press(&mut rt, "boat-setup-i4");
    assert!(shown(&rt, "boat-progress"));
    press(&mut rt, "boat-hide");
    assert!(!shown(&rt, "boat-setup"));
    press(&mut rt, "boat-setup-i4");
    press(&mut rt, "boat-setup-cancel");
    key(&mut rt, Key::Escape);
    assert!(shown(&rt, "boat-hide"));
    press(&mut rt, "boat-setup-cancel");
    assert!(sent(&recorder).is_empty());
    press(&mut rt, "boat-cancel-go");
    assert_eq!(sent(&recorder), [Command::Cancel { id: "i4".into() }]);
}

#[test]
fn a_machine_that_finishes_while_asking_cannot_be_cancelled() {
    let (mut rt, recorder) = runtime(scenes::cancel_setup);
    rt.update(|s, _| {
        let mut fleet = s.store.fleet.clone().unwrap();
        crate::scenes::motion::machines::boat_join(&mut fleet);
        crate::machines::scenes::with_fleet(s, fleet);
    });
    rt.frame(0.);
    assert!(shown(&rt, "boat-hide") && !shown(&rt, "boat-cancel-go"));
    key(&mut rt, Key::Enter);
    assert!(sent(&recorder).is_empty());
}
