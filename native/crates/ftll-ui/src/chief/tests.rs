use ftll_client::Outbox;
use ftll_protocol::{Command, Delivery, RequestId, ThreadId};
use rune::{Env, Runtime};
use std::sync::{Arc, Mutex};

use super::scenes;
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

fn runtime(scene: fn(&mut State)) -> (Runtime<State>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    scene(&mut state);
    state.outbox = Some(recorder.clone());
    let mut rt = Runtime::new(
        state,
        view,
        (1440.0, 900.0),
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    (rt, recorder)
}

fn press(rt: &mut Runtime<State>, key: &str) {
    assert!(rt.find(key).is_some(), "{key} is on screen");
    rt.click(key);
    rt.frame(1.0 / 60.0);
}

use ftll_client::{Topic, Update};
use ftll_protocol::{ErrorCode, Reply, RpcError, StreamItem, captain, chief as wire};
use rune::{Key, KeyEvent, Mods};

#[test]
fn shortcut_waits_for_placement_and_a_late_reply_cannot_steal_focus() {
    let (mut rt, sent) = runtime(crate::scenes::projects);
    rt.key(KeyEvent {
        key: Key::Command('0'),
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    });
    rt.frame(1. / 60.);
    assert!(matches!(
        sent.0.lock().unwrap().last(),
        Some(Command::Chief(wire::Command::Open))
    ));
    let mut placed = State::default();
    scenes::today(&mut placed);
    rt.update(|s: &mut State, _| {
        s.select("t-copy".into());
        s.apply(Update::Replied {
            request: s.chief.control.clone().unwrap(),
            reply: Reply::Chief(wire::Reply::Chief(Box::new(
                placed.chief.snapshot.clone().unwrap(),
            ))),
        });
        s.apply(Update::Stream {
            topic: Topic::Hub,
            item: StreamItem::Hub(Box::new(placed.store.hubs.clone())),
        });
    });
    rt.frame(1. / 60.);
    assert_eq!(rt.state.selected, Some("t-copy".into()));
    press(&mut rt, "chief-open");
    assert_eq!(rt.state.selected, Some("chief-chat".into()));
    assert!(rt.find("chief-inspector").is_some());
    press(&mut rt, "chief-pause");
    press(&mut rt, "chief-duration-manual");
    press(&mut rt, "chief-keep");
    assert!(matches!(
        sent.0.lock().unwrap().last(),
        Some(Command::Chief(wire::Command::Pause { stop_work: false }))
    ));
    rt.update(|s: &mut State, _| {
        s.store.hubs.chief.as_mut().unwrap().state = wire::State::Paused;
        s.composer.set_draft("Start an errand");
        s.submit(false);
    });
    rt.frame(1. / 60.);
    assert_eq!(rt.state.composer.draft.text, "Start an errand");
    assert!(rt.find("chief-resume").is_some());
}

#[test]
fn edits_keep_their_base_revision_and_survive_a_conflict() {
    let (mut rt, sent) = runtime(scenes::memory);
    press(&mut rt, "chief-edit-0");
    rt.update(|s: &mut State, _| {
        s.chief.edit.as_mut().unwrap().draft = rune::TextEdit::new("Keep this edit.")
    });
    rt.frame(1. / 60.);
    press(&mut rt, "chief-save");
    assert!(
        matches!(sent.0.lock().unwrap().last(), Some(Command::Captain(captain::Command::DriveWrite {
        path, expected_revision: 2, text, ..
    })) if path == wire::PROFILE && text == "Keep this edit.")
    );
    let request = rt.state.chief.edit.as_ref().unwrap().saving.clone().unwrap();
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Failed {
            request: request.clone(),
            command: None,
            error: RpcError::new(ErrorCode::Conflict, "changed"),
        })
    });
    rt.frame(1. / 60.);
    assert_eq!(
        rt.state.chief.edit.as_ref().unwrap().draft.text,
        "Keep this edit."
    );
    press(&mut rt, "chief-discard");
    press(&mut rt, "chief-tab-2");
    assert!(matches!(
        sent.0.lock().unwrap().last(),
        Some(Command::Chief(wire::Command::Activity))
    ));
}

#[test]
fn asking_from_swarms_waits_for_the_thread_and_leaves_an_unsent_draft() {
    let (mut rt, _) = runtime(crate::swarms::scenes::empty);
    press(&mut rt, "swarms-ask-commander");
    let mut placed = State::default();
    scenes::today(&mut placed);
    rt.update(|s: &mut State, _| {
        s.apply(Update::Stream {
            topic: Topic::Hub,
            item: StreamItem::Hub(Box::new(placed.store.hubs.clone())),
        });
    });
    rt.frame(1. / 60.);
    assert_eq!(rt.state.composer.draft.text, "Start a swarm for …");
    rt.update(|s: &mut State, _| {
        s.composer.set_draft("I’m still writing");
        s.open_swarms();
    });
    rt.frame(1. / 60.);
    press(&mut rt, "swarms-ask-commander");
    assert_eq!(rt.state.composer.draft.text, "I’m still writing");
}

#[test]
fn reviewing_a_suggestion_uses_the_displayed_revision_and_return_opens_the_facts() {
    let (mut rt, sent) = runtime(scenes::memory);
    press(&mut rt, "chief-promote-12");
    assert!(matches!(
        sent.0.lock().unwrap().last(),
        Some(Command::Chief(wire::Command::Review {
            proposal: 12,
            revision: Some(2)
        }))
    ));
    let (mut rt, _) = runtime(scenes::memory);
    press(&mut rt, "chief-source-12");
    assert_eq!(rt.state.selected, Some("t-proto".into()));
    let (mut rt, _) = runtime(scenes::catch_up);
    assert!(rt.find("chief-brief-signature").is_some());
    press(&mut rt, "chief-brief-chat");
    assert!(rt.find("chief-byline-item-1").is_some());
    assert!(rt.find("chief-byline-item-0").is_none());
    let (mut rt, _) = runtime(scenes::catch_up);
    press(&mut rt, "chief-brief-read");
    assert!(rt.find("queue-brief-page").is_some());
    let (mut rt, _) = runtime(scenes::morning);
    assert!(rt.find("brief-construct").is_some());
    assert!(rt.find("decision-diagram-0").is_some());
    assert!(rt.find("decision-diagram-1").is_some());
    press(&mut rt, "brief-review-decision");
    assert_eq!(rt.state.queue.open.as_deref(), Some("notice:n:merge"));
    assert!(rt.find("decision-summary").is_some());
    press(&mut rt, "decision-link-0");
    assert!(rt.state.queue.open.is_none());
    assert_eq!(rt.state.selected.as_ref().unwrap().as_str(), "t-proto");
}

/// A click on the drawn control must reach it before the transition settles.
/// Runtime::click would first finish the animation and hide a stale hit area.
#[test]
fn read_opens_the_brief_at_its_painted_position_during_a_screen_change() {
    for frames in [4, 9, 36] {
        let (mut rt, _) = runtime(|s| {
            scenes::catch_up(s);
            s.select("t-copy".into());
        });
        rt.click("chief-open");
        for _ in 0..frames {
            rt.frame(1. / 60.);
        }
        let (rect, opacity) = rt.presented("chief-brief-read").expect("Read is drawn");
        let [x, y, w, h] = rect;
        let (x, y) = (x + w / 2., y + h / 2.);
        assert!(
            opacity > 0. && x < 1440. && y < 900.,
            "frame {frames}, {rect:?} at {opacity}"
        );
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1. / 60.);
        assert!(
            rt.find("queue-brief-page").is_some(),
            "Read missed on frame {frames} at {rect:?}"
        );
    }
}

#[test]
fn today_opens_idea_activity_and_undo_targets_the_selected_route() {
    let (mut rt, sent) = runtime(scenes::today);
    press(&mut rt, "chief-ideas");
    assert!(matches!(
        sent.0.lock().unwrap().last(),
        Some(Command::Chief(wire::Command::Activity))
    ));
    let (mut rt, sent) = runtime(|s| {
        scenes::activity(s);
        let failure = s.chief.activity.last_mut().unwrap();
        failure.action = "chief.errand".into();
        failure.summary.clone_from(&failure.action);
        failure.outcome = "refused: Daily budget reached".into();
    });
    let rows = rt.elements();
    assert!(rows.iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|t| t.contains("Refused: Daily budget reached"))
    }));
    assert!(rows.iter().any(|e| e.text.as_deref() == Some("Started a thread")));
    for status in ["started", "attention", "Sent to the lead"] {
        assert!(
            !rows
                .iter()
                .any(|e| e.text.as_deref().is_some_and(|t| t.ends_with(status)))
        );
    }
    press(&mut rt, "chief-undo-17");
    assert!(matches!(
        sent.0.lock().unwrap().last(),
        Some(Command::Chief(wire::Command::UndoIdea { idea: 17 }))
    ));

    let (mut rt, sent) = runtime(scenes::ideas);
    press(&mut rt, "decision-link-0");
    assert!(rt.state.queue.open.is_none());
    assert!(matches!(
        sent.0.lock().unwrap().last(),
        Some(Command::Chief(wire::Command::Activity))
    ));
}

#[test]
fn a_pause_uses_one_duration_and_never_remembers_a_request_to_stop_work() {
    let (mut rt, sent) = runtime(scenes::today);
    press(&mut rt, "chief-pause");
    press(&mut rt, "chief-duration-morning");
    press(&mut rt, "chief-stop");
    press(&mut rt, "chief-cancel");
    press(&mut rt, "chief-pause");
    press(&mut rt, "chief-keep");
    let now = rt.state.sidebar.now();
    assert!(matches!(sent.0.lock().unwrap().last(),
        Some(Command::Chief(wire::Command::PauseUntil {until, stop_work: false})) if *until == now + 3_600_000));
    let (mut rt, sent) = runtime(scenes::pause);
    press(&mut rt, "chief-duration-morning");
    press(&mut rt, "chief-stop");
    press(&mut rt, "chief-keep");
    let zone = ftll_client::device::local_zone();
    let tomorrow = jiff::Timestamp::from_millisecond(now)
        .unwrap()
        .to_zoned(zone.clone())
        .date()
        .tomorrow()
        .unwrap();
    let at = tomorrow
        .at(9, 0, 0, 0)
        .to_zoned(zone)
        .unwrap()
        .timestamp()
        .as_millisecond();
    assert!(matches!(sent.0.lock().unwrap().last(),
        Some(Command::Chief(wire::Command::PauseUntil {until, stop_work: true})) if *until == at));
}

#[test]
fn the_overview_can_collapse_filter_activity_and_append_to_the_profile_it_read() {
    let (mut rt, _) = runtime(scenes::activity);
    press(&mut rt, "chief-panel");
    assert!(rt.find("chief-inspector").is_none());
    press(&mut rt, "chief-panel");
    press(&mut rt, "chief-filter");
    rt.update(|s: &mut State, _| {
        s.chief.filter = Some(rune::TextEdit::new("base image"));
    });
    rt.frame(1. / 60.);
    assert!(rt.find("chief-undo-17").is_none());
    assert!(rt.find("chief-event-2").is_some());
    press(&mut rt, "chief-filter");
    assert!(rt.find("chief-undo-17").is_some());

    let (mut rt, sent) = runtime(scenes::memory);
    let before = rt.state.chief.files[0].as_ref().unwrap().1.clone();
    press(&mut rt, "chief-add-memory");
    rt.update(|s: &mut State, _| {
        s.chief.edit.as_mut().unwrap().draft = rune::TextEdit::new("Keep drafts offline.");
        s.chief.files[0] = Some((3, "An edit on another device.".into()));
    });
    rt.frame(1. / 60.);
    press(&mut rt, "chief-save");
    assert!(matches!(sent.0.lock().unwrap().last(),
        Some(Command::Captain(captain::Command::DriveWrite {text, expected_revision: 2, ..}))
            if *text == format!("{before}\n\nKeep drafts offline.")));
}

#[test]
fn the_inline_question_opens_the_exact_choice_for_review_before_sending() {
    let (mut rt, sent) = runtime(scenes::today);
    let rows = rt.elements();
    assert!(rows.iter().any(|e| e.text.as_deref() == Some("6 open · 8 fixed")));
    assert!(
        rows.iter()
            .any(|e| e.text.as_deref() == Some("Pair a new machine"))
    );
    assert!(
        !rows
            .iter()
            .any(|e| e.text.as_deref().is_some_and(|t| t.contains("Recommended")))
    );
    for _ in 0..45 {
        rt.frame(1. / 60.);
    }
    let (x, y) = rt.find("chief-decision-notice:n:merge").unwrap();
    rt.pointer_move(x, y);
    for _ in 0..75 {
        rt.frame(1. / 60.);
    }
    assert_eq!(
        rt.help_tooltip().unwrap().0,
        "Allow pairing links to last 30 minutes instead of 15?"
    );
    press(&mut rt, "chief-review");
    assert_eq!(rt.state.queue.open.as_deref(), Some("notice:n:merge"));
    rt.update(|s: &mut State, _| s.close_entry());
    rt.frame(1. / 60.);
    press(&mut rt, "chief-choice-1");
    rt.update(|s: &mut State, _| s.close_entry());
    rt.frame(1. / 60.);
    press(&mut rt, "chief-choice-1");
    // Opening the Inbox can send a Seen heartbeat. Only Submit may answer.
    let answers = || {
        sent.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|command| match command {
                Command::Queue(ftll_protocol::queue::Command::Answer { entry, answer }) => {
                    Some((entry.clone(), answer.clone()))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(answers().is_empty());
    assert!(rt.state.can_submit(&"notice:n:merge".into()));
    press(&mut rt, "submit-notice:n:merge");
    assert_eq!(
        answers(),
        [(
            "notice:n:merge".into(),
            ftll_protocol::queue::Answer::Text {
                text: "Allow 30 minutes".into()
            }
        )]
    );
    let (rt, _) = runtime(|s| {
        scenes::today(s);
        s.store.queue.as_mut().unwrap().entries[0].recommended = Some(1);
    });
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Allow 30 minutes · Recommended"))
    );

    let (mut rt, _) = runtime(scenes::catch_up);
    press(&mut rt, "chief-brief-request");
    assert_eq!(rt.state.queue.open.as_deref(), Some("notice:n:merge"));
    let (mut rt, _) = runtime(scenes::catch_up);
    press(&mut rt, "chief-brief-completed");
    assert_eq!(rt.state.selected, Some("t-sqlite".into()));
}
