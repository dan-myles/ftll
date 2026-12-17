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
fn the_swarm_title_edits_its_project_without_renaming_the_folder() {
    let (mut rt, recorder) = runtime(crate::organize::identity::scene);
    press(&mut rt, "hub-edit-identity");
    rt.key(rune::KeyEvent {
        key: rune::Key::Text("Handbook".into()),
        mods: Default::default(),
    });
    rt.frame(1.0 / 60.0);
    let elements = rt.elements();
    for label in [
        "None", "Branch", "Web", "Terminal", "Server", "Document", "Agent", "Tools",
    ] {
        let key = format!("identity-{}", label.to_lowercase());
        let icon = elements.iter().find(|e| e.key.as_deref() == Some(&key)).unwrap();
        assert_eq!(icon.label.as_deref(), Some(label));
        assert_eq!(icon.help.as_deref(), Some(label));
    }
    for (key, target) in [
        (rune::Key::Tab, "identity-branch"),
        (rune::Key::Left, "identity-none"),
        (rune::Key::Left, "identity-tools"),
    ] {
        rt.key(rune::KeyEvent {
            key,
            mods: Default::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some(target) && e.focus_visible && e.item_selected),
            "{target}"
        );
    }
    press(&mut rt, "identity-branch");
    rt.key(rune::KeyEvent {
        key: rune::Key::Right,
        mods: Default::default(),
    });
    rt.frame(1.0 / 60.0);
    press(&mut rt, "identity-save");
    assert_eq!(
        last(&recorder),
        Command::ProjectIdentity {
            project: "p-ftll".into(),
            name: "Handbook".into(),
            icon: Some(ftll_protocol::sidebar::ProjectIcon::Web),
            color: None,
        }
    );
    assert!(rt.find("project-identity").is_none());
    assert_eq!(
        rt.state.store.shell.projects[0].name, "ftll",
        "wait for the satellite's event"
    );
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

// Hub finish (H11)

#[test]
fn the_project_overview_routes_activity_and_keeps_an_answer_bound_to_its_question() {
    let (mut rt, recorder) = runtime(super::scenes::overview);
    let elements = rt.elements();
    let words = elements
        .iter()
        .filter_map(|e| e.text.as_deref())
        .collect::<Vec<_>>();
    assert!(rt.find("activity-key").is_some() && words.contains(&"Running") && words.contains(&"Finished"));
    assert!(words.iter().any(|t| t.contains("rpc.rs") && !t.contains('`')));
    press(&mut rt, "workspace-pause");
    assert!(
        matches!(last(&recorder), Command::Hub(hub::Command::Pause { project, paused: true, expected_revision: 0 }) if project.as_str() == "p-ftll")
    );
    assert!(rt.find("workspace-resume").is_none(), "wait for confirmation");
    hubs_now(&mut rt, |hub| {
        hub.paused = true;
        hub.pause_revision = 1;
    });
    assert!(rt.state.swarm_facts().paused);
    press(&mut rt, "workspace-resume");
    assert!(
        matches!(last(&recorder), Command::Hub(hub::Command::Pause { project, paused: false, expected_revision: 1 }) if project.as_str() == "p-ftll")
    );
    hubs_now(&mut rt, |hub| {
        hub.paused = false;
        hub.pause_revision = 2;
    });
    press(&mut rt, "hub-activity-all");
    assert!(rt.find("hub-recent").is_some());
    press(&mut rt, "workspace-filter");
    assert!(rt.find("hub-activity-chart").is_none());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref().is_some_and(|v| v.starts_with("ftll_thread · ")))
    );
    press(&mut rt, "workspace-filter");
    assert!(rt.find("hub-activity-chart").is_some());
    press(&mut rt, "workspace-back");
    press(&mut rt, "workspace-answer");
    press(&mut rt, "workspace-choice-1");
    press(&mut rt, "workspace-later");
    assert!(rt.find("workspace-send").is_none());
    press(&mut rt, "workspace-answer");
    press(&mut rt, "workspace-choice-1");
    // A replacement with the same key must not inherit the selection.
    let before = recorder.0.lock().unwrap().len();
    rt.update(|s: &mut State, _| {
        let entry = s
            .store
            .queue
            .as_mut()
            .unwrap()
            .entries
            .iter_mut()
            .find(|e| e.key == "notice:n:merge")
            .unwrap();
        entry.options.swap(0, 1);
    });
    rt.frame(1. / 60.);
    assert!(rt.find("workspace-send").is_none());
    assert_eq!(recorder.0.lock().unwrap().len(), before);
    press(&mut rt, "workspace-answer");
    press(&mut rt, "workspace-choice-0");
    press(&mut rt, "workspace-send");
    assert!(
        matches!(last(&recorder), Command::Queue(ftll_protocol::queue::Command::Answer{entry,answer:ftll_protocol::queue::Answer::Text{text}})
        if entry=="notice:n:merge" && text=="Hold it until the event log lands")
    );
    press(&mut rt, "panel-tab-swarm-chat");
    assert!(rt.find("hub-overview").is_some());
    press(&mut rt, "hub-full-overview");
    assert!(rt.find("workspace-overview").is_some());
    press(&mut rt, "panel-tab-swarm-threads");
    assert!(rt.find("hub-threads").is_some());
}

/// Drags `key` by `dx`, `dy` in six steps, a frame each.
fn drag(rt: &mut Runtime<State>, key: &str, dx: f32, dy: f32) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} is on screen"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    for step in 1..=6 {
        let f = step as f32 / 6.0;
        rt.pointer_move(x + dx * f, y + dy * f);
        rt.frame(1.0 / 60.0);
    }
    rt.pointer_up(x + dx, y + dy);
    rt.frame(1.0 / 60.0);
}

#[test]
fn the_swarm_page_groups_its_threads_folds_background_turns_and_drags_its_split() {
    // Settled and Archived stay folded until opened.
    let (mut rt, _) = runtime(super::scenes::threads);
    for group in ["waiting", "working", "idle", "reminder", "settled"] {
        assert!(rt.find(&format!("hub-threads-{group}")).is_some(), "{group}");
    }
    assert!(rt.find("hub-thread-t-proto").is_some() && rt.find("hub-thread-t-pm").is_none());
    assert!(rt.find("hub-thread-t-icons").is_none() && rt.find("hub-thread-t-old").is_none());
    rt.wheel(720., 560., -260.);
    rt.frame(1. / 60.);
    press(&mut rt, "hub-threads-archived");
    assert!(rt.find("hub-thread-t-old").is_some());
    press(&mut rt, "hub-threads-settled");
    assert!(rt.find("hub-thread-t-icons").is_some(), "Settled opens");
    press(&mut rt, "hub-thread-t-docs");
    assert_eq!(rt.state.selected, Some("t-docs".into()), "a row opens its thread");

    // The Outbox leads the overview; its notice opens in the Inbox.
    let (mut rt, _) = runtime(super::scenes::split);
    press(&mut rt, "hub-outbox-notice:n:merge");
    assert_eq!(rt.state.queue.open.as_deref(), Some("notice:n:merge"));

    // For me: the turn a worker's finish started folds into its wake's card, which opens it.
    let (mut rt, recorder) = runtime(super::scenes::page);
    assert!(rt.find("turn-rb").is_some() && rt.find("row-hb3").is_none());
    assert!(rt.find("row-h2").is_some(), "the answer to the user stays");
    // At this width the folded turn can start above the chat viewport.
    let toggle = |rt: &mut Runtime<State>| {
        rt.update(|_, tx| {
            tx.instant();
            tx.scroll_into_view("turn-rb");
        });
        rt.frame(1. / 60.);
        press(rt, "turn-rb");
    };
    toggle(&mut rt);
    assert!(rt.find("row-hb3").is_some(), "the folded turn opens in place");
    toggle(&mut rt);
    assert!(rt.find("row-hb3").is_none());
    // All activity: every turn, its wake a quiet line again.
    press(&mut rt, "hub-filter-All activity");
    assert!(rt.find("row-hb3").is_some() && rt.find("wake-hb1").is_some());
    press(&mut rt, "hub-filter-For me");
    assert!(rt.find("row-hb3").is_none());

    // The split: the overview's edge drags its width, within the page's bounds.
    let before = super::split_width(&rt.state, 1180.0);
    drag(&mut rt, "hub-split-grip", -80.0, 0.0);
    assert_eq!(rt.state.hub.split, Some(before + 80.0));
    drag(&mut rt, "hub-split-grip", -2_000.0, 0.0);
    assert_eq!(
        rt.state.hub.split,
        Some(super::split_limit(&rt.state, 1180.0).round()),
        "the composer keeps its minimum width"
    );

    // Picking the orchestrator's model in its chat is the swarm's model too.
    rt.update(|s: &mut State, _| s.choose_model("opencode/gpt-oss".into()));
    rt.frame(1.0 / 60.0);
    let sent = recorder.0.lock().unwrap().clone();
    assert!(
        sent.iter().any(|c| matches!(
            c,
            Command::Hub(hub::Command::Configure { settings, .. })
                if settings.model.as_deref() == Some("opencode/gpt-oss")
        )),
        "{sent:?}"
    );
}

#[test]
fn swarm_rows_reorder_by_drag_count_unread_and_settings_starts_stops_and_mutes_them() {
    let (mut rt, recorder) = runtime(|s: &mut State| {
        super::scenes::sidebar(s);
        let mut site = super::scenes::hub();
        site.project = "p-site".into();
        (site.pm, site.sessions) = (Some("t-pm-site".into()), vec!["t-pm-site".into()]);
        site.workers.clear();
        super::scenes::with_hubs(s, vec![super::scenes::hub(), site]);
    });
    let names: Vec<String> = rt.state.orchestrators.iter().map(|o| o.id.clone()).collect();
    assert_eq!(names, ["p-ftll", "p-site"], "unranked: by name");
    drag(
        &mut rt,
        "orchestrator-p-ftll",
        0.0,
        crate::theme::size::THREAD_TWO,
    );
    assert_eq!(
        last(&recorder),
        Command::Hub(hub::Command::Reorder {
            projects: vec!["p-site".into(), "p-ftll".into()]
        })
    );
    assert_ne!(rt.state.hub.open, Some("p-ftll".into()), "a drag isn't a press");
    // The commander's order is the one shown.
    let mut hubs = rt.state.store.hubs.clone();
    hubs.hubs[0].rank = Some(1);
    hubs.hubs[1].rank = Some(0);
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Stream {
            topic: Topic::Hub,
            item: StreamItem::Hub(Box::new(hubs)),
        })
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.orchestrators[0].id, "p-site");
    // A reply you haven't read in one of its threads counts on its row.
    assert_eq!(rt.state.orchestrators[1].unread, 0);
    rt.update(|s: &mut State, _| {
        s.apply(Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Event(ftll_protocol::EventRecord {
                seq: ftll_protocol::Seq(500),
                at: 500,
                event: ftll_protocol::Event::ThreadUnreadSet {
                    thread: "t-stream".into(),
                    unread: true,
                },
            }),
        });
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.orchestrators[1].unread, 1,
        "t-stream is one of its agents"
    );

    // Settings › Swarms: stop one, start the other, turn messages off.
    let (mut rt, recorder) = runtime(crate::settings::scenes::swarms);
    press(&mut rt, "settings-swarm-messages-p-ftll");
    assert_eq!(
        last(&recorder),
        Command::Hub(hub::Command::Configure {
            project: "p-ftll".into(),
            settings: hub::Settings {
                accept_messages: Some(false),
                ..hub::Settings::default()
            }
        })
    );
    press(&mut rt, "settings-swarm-stop-p-ftll");
    assert_eq!(
        last(&recorder),
        Command::Hub(hub::Command::Disable {
            project: "p-ftll".into()
        })
    );
    press(&mut rt, "settings-swarm-start-p-site");
    assert!(matches!(
        last(&recorder),
        Command::Hub(hub::Command::Enable { project, .. }) if project.as_str() == "p-site"
    ));
    assert_eq!(
        rt.state.hub.open,
        Some("p-site".into()),
        "starting opens its page"
    );
}

/// S5: every thread an agent started reads "agent", also the ones older than the 50 a hub
/// snapshot lists; the user's own thread reads "yours".
#[test]
fn every_thread_an_agent_started_reads_agent_past_the_hubs_newest_fifty() {
    let (rt, _) = runtime(super::scenes::sixty_agents);
    let label = |key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .and_then(|e| e.label)
            .unwrap_or_else(|| panic!("{key} is on screen"))
    };
    for n in 0..10 {
        let words = label(&format!("hub-thread-t-a{n:02}"));
        assert!(words.contains("agent"), "older than the newest 50: {words}");
    }
    assert!(
        label("hub-thread-t-a10").contains("agent"),
        "one the hub lists too"
    );
    assert!(label("hub-thread-t-mine").contains("yours"));
}
