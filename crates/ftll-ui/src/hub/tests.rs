//! Swarms driven as a person would: the project menu starts one, its row opens its page, the
//! page's buttons send the commander's commands, and the chat follows a fresh session.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Topic, Update};
use ftll_protocol::hub::{self, Alert, AlertKind, HubState, Hubs};
use ftll_protocol::{Command, Delivery, RequestId, StreamItem, ThreadId};
use rune::{Env, Runtime};

use crate::app::{self, State};
use crate::sidebar::{MenuState, Target};
use crate::view;
use crate::widgets::MenuAt;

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

fn last(recorder: &Recorder) -> Command {
    recorder
        .0
        .lock()
        .unwrap()
        .last()
        .cloned()
        .expect("a command was sent")
}

fn hubs_now(rt: &mut Runtime<State>, change: impl FnOnce(&mut hub::Hub)) {
    let mut hubs = rt.state.store.hubs.clone();
    change(&mut hubs.hubs[0]);
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Stream {
            topic: Topic::Hub,
            item: StreamItem::Hub(Box::new(Hubs {
                hubs: hubs.hubs,
                ..Hubs::default()
            })),
        })
    });
    rt.frame(1.0 / 60.0);
}

#[test]
fn a_swarm_row_opens_its_page_whose_buttons_send_the_hub_commands() {
    let (mut rt, recorder) = runtime(super::scenes::sidebar);
    assert!(rt.find("thread-t-stream").is_some());
    assert!(
        rt.find("thread-t-pm").is_none(),
        "the orchestrator's thread is the swarm's row"
    );
    press(&mut rt, "orchestrator-p-ftll");
    assert!(rt.find("hub-overview").is_some(), "the swarm's page");
    assert_eq!(rt.state.selected, Some("t-pm".into()), "its chat beside it");
    assert!(rt.find("hub-agent-t-proto").is_some());

    press(&mut rt, "hub-wake");
    assert_eq!(
        last(&recorder),
        Command::Hub(hub::Command::Wake {
            project: "p-ftll".into()
        })
    );
    hubs_now(&mut rt, |hub| {
        hub.state = HubState::Waiting;
        hub.alert = Some(Alert {
            kind: AlertKind::Failures,
            message: "Its last 5 turns failed, so it stopped until you resume it.".into(),
            at: 0,
            until: None,
        });
    });
    press(&mut rt, "hub-resume");
    assert_eq!(
        last(&recorder),
        Command::Hub(hub::Command::Reset {
            project: "p-ftll".into()
        })
    );
    // A fresh session takes over the chat, the page stays.
    hubs_now(&mut rt, |hub| {
        hub.pm = Some("t-pm2".into());
        hub.sessions.push("t-pm2".into());
    });
    assert_eq!(rt.state.selected, Some("t-pm2".into()));
    assert!(rt.find("hub-overview").is_some());
    press(&mut rt, "hub-stop");
    assert_eq!(
        last(&recorder),
        Command::Hub(hub::Command::Disable {
            project: "p-ftll".into()
        })
    );
    // Opening another thread leaves the page.
    press(&mut rt, "thread-t-sqlite");
    assert!(rt.find("hub-overview").is_none());
}

#[test]
fn a_projects_menu_starts_its_swarm_and_opens_the_page() {
    let (mut rt, recorder) = runtime(|s| {
        crate::machines::scenes::screen(s);
        s.machines.open = false;
    });
    rt.update(|s: &mut State, _| {
        s.sidebar.menu = Some(MenuState::new(
            Target::Project("p-site".into()),
            MenuAt::Point(200.0, 200.0),
        ));
    });
    rt.frame(1.0 / 60.0);
    press(&mut rt, "menu-project-swarm");
    assert_eq!(
        last(&recorder),
        Command::Hub(hub::Command::Enable {
            project: "p-site".into(),
            goal: None,
            machine: None,
        })
    );
    assert_eq!(rt.state.hub.open, Some("p-site".into()));
    assert!(rt.find("hub-chat-waiting").is_some(), "no orchestrator yet");
}

#[test]
fn swarm_actions_apply_when_they_should_and_a_swarm_that_comes_to_wait_notifies_once() {
    use super::keys::{RESUME, START, WAKE};
    let (mut rt, recorder) = runtime(super::scenes::sidebar);
    let notes = Arc::new(crate::notify::Recorder::default());
    let sink = notes.clone();
    rt.update(move |s: &mut State, _| s.notify.sink = Some(sink.clone()));
    let run = |rt: &mut Runtime<State>, id: &'static str| {
        let ran = Arc::new(Mutex::new(false));
        let out = ran.clone();
        rt.update(move |s: &mut State, tx| {
            *out.lock().unwrap() = s.run_action(crate::keys::find(id).unwrap(), tx);
        });
        rt.frame(1.0 / 60.0);
        *ran.lock().unwrap()
    };
    // A thread of a project whose swarm is on: nothing to start, and no swarm page to wake.
    assert!(!run(&mut rt, START));
    assert!(!run(&mut rt, WAKE));
    press(&mut rt, "orchestrator-p-ftll");
    assert!(run(&mut rt, WAKE));
    assert_eq!(
        last(&recorder),
        Command::Hub(hub::Command::Wake {
            project: "p-ftll".into()
        })
    );
    assert!(!run(&mut rt, RESUME), "nothing to resume");

    // Nothing waits; then, away from its page, the brake trips: one notification.
    hubs_now(&mut rt, |hub| {
        for worker in &mut hub.workers {
            worker.status = ftll_protocol::ThreadStatus::Idle;
        }
    });
    press(&mut rt, "thread-t-sqlite");
    let paused = |hub: &mut hub::Hub| {
        hub.state = HubState::Waiting;
        hub.alert = Some(Alert {
            kind: AlertKind::Churn,
            message: "Paused.".into(),
            at: 0,
            until: None,
        });
    };
    hubs_now(&mut rt, paused);
    hubs_now(&mut rt, paused);
    let posted = notes.posted.lock().unwrap().clone();
    assert_eq!(posted.len(), 1, "{posted:?}");
    assert_eq!(
        (posted[0].id.as_str(), posted[0].body.as_str()),
        ("swarm-p-ftll", "Paused")
    );
    assert!(notes.badges.lock().unwrap().last().is_some_and(|n| *n >= 1));
    // Clicking it opens the swarm, where Resume applies.
    rt.update(|s: &mut State, _| s.open_notified("swarm-p-ftll"));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.hub.open, Some("p-ftll".into()));
    assert!(run(&mut rt, RESUME));
    assert_eq!(
        last(&recorder),
        Command::Hub(hub::Command::Reset {
            project: "p-ftll".into()
        })
    );
}

/// A swarm set up but never started says what it does and starts from its page: one Start, no
/// chat to wait on and no Wake or Stop.
#[test]
fn a_swarm_never_started_starts_from_its_page() {
    let (mut rt, recorder) = runtime(crate::hub::scenes::empty);
    assert!(rt.find("hub-start-state").is_some(), "the page says how to begin");
    assert!(rt.find("hub-wake").is_none() && rt.find("hub-stop").is_none());
    press(&mut rt, "hub-start");
    assert_eq!(
        last(&recorder),
        Command::Hub(hub::Command::Enable {
            project: "p-ftll".into(),
            goal: None,
            machine: None,
        })
    );
}
