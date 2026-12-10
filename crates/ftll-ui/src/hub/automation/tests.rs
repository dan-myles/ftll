//! Automations driven as a person would: from a swarm's page into the editor, typing a name and
//! a brief, picking a schedule; the commander's words for it arrive for the latest schedule only;
//! Save sends the create and closes on its answer. On the screen, Pause sends its command, ⌘K's
//! action opens it, and a webhook's secret shows once.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Update};
use ftll_protocol::automation::{self as auto, Action, Preview, Schedule, Trigger};
use ftll_protocol::{Command, Delivery, Reply, RequestId, RpcError, ThreadId};
use rune::{Env, Runtime};

use crate::app::{self, State};
use crate::view;

#[derive(Default)]
struct Recorder(Mutex<Vec<(RequestId, Command)>>);

impl Outbox for Recorder {
    fn send(&self, command: Command) -> RequestId {
        let mut sent = self.0.lock().unwrap();
        let id = RequestId(format!("r{}", sent.len() + 1));
        sent.push((id.clone(), command));
        id
    }

    fn resend(&self, _: RequestId, _: Command, _: Delivery) {}

    fn watch(&self, _: ThreadId) {}

    fn unwatch(&self, _: ThreadId) {}
}

impl Recorder {
    fn last(&self) -> (RequestId, Command) {
        self.0
            .lock()
            .unwrap()
            .last()
            .cloned()
            .expect("a command was sent")
    }

    fn automation(&self) -> Vec<(RequestId, auto::Command)> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(id, c)| match c {
                Command::Automation(c) => Some((id.clone(), c.clone())),
                _ => None,
            })
            .collect()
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
        (1180.0, 2400.0),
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

fn step(rt: &mut Runtime<State>) {
    rt.frame(1.0 / 60.0);
    rt.frame(2.0 / 60.0);
}

fn press(rt: &mut Runtime<State>, key: &str) {
    assert!(rt.find(key).is_some(), "{key} is on screen");
    rt.click(key);
    step(rt);
}

fn type_into(rt: &mut Runtime<State>, key: &str, text: &str) {
    press(rt, key);
    rt.paste(text);
    step(rt);
}

fn answer(rt: &mut Runtime<State>, request: RequestId, outcome: Result<Reply, RpcError>) {
    rt.update(move |s: &mut State, _| {
        s.apply(match outcome {
            Ok(reply) => Update::Replied { request, reply },
            Err(error) => Update::Failed {
                request,
                command: None,
                error,
            },
        })
    });
    step(rt);
}

fn preview(words: &str) -> Reply {
    Reply::Automation(auto::Reply::Preview {
        preview: Preview {
            words: words.into(),
            next: vec!["Sat 6 Dec, 06:47 GMT".into()],
        },
    })
}

#[test]
fn a_swarm_page_makes_an_automation_whose_words_follow_the_latest_schedule() {
    let (mut rt, recorder) = runtime(crate::hub::scenes::page);
    press(&mut rt, "hub-automation-new");
    assert!(
        rt.find("automation-editor").is_some(),
        "the editor, on its own screen"
    );
    assert_eq!(rt.state.hub.automations.project, Some("p-ftll".into()));
    // Every hour is where a new one starts; the commander is asked for its words.
    let (first, asked) = recorder.automation().last().cloned().unwrap();
    assert_eq!(
        asked,
        auto::Command::Preview {
            schedule: Schedule::Interval { every_ms: 3_600_000 }
        }
    );
    type_into(&mut rt, "automation-name", "Check CI");
    press(&mut rt, "automation-unit-minutes");
    let (latest, asked) = recorder.automation().last().cloned().unwrap();
    assert_eq!(
        asked,
        auto::Command::Preview {
            schedule: Schedule::Interval { every_ms: 60_000 }
        }
    );
    // The answer for the schedule since changed is dropped; the latest one shows.
    answer(&mut rt, first, Ok(preview("Every hour")));
    assert!(rt.find("automation-words").is_none());
    answer(&mut rt, latest, Ok(preview("Every minute")));
    assert!(rt.find("automation-words").is_some());
    // Saving without a brief says what's missing and sends nothing.
    let before = recorder.automation().len();
    press(&mut rt, "automation-save");
    assert!(rt.find("automation-error").is_some());
    assert_eq!(recorder.automation().len(), before);
    type_into(&mut rt, "automation-brief", "Look at the failing checks");
    press(&mut rt, "automation-save");
    let (save, sent) = recorder.automation().last().cloned().unwrap();
    let auto::Command::Create { project, draft } = sent else {
        panic!("a create, not {sent:?}")
    };
    assert_eq!(project.as_str(), "p-ftll");
    assert_eq!(draft.name, "Check CI");
    assert_eq!(
        draft.trigger,
        Trigger::Schedule {
            schedule: Schedule::Interval { every_ms: 60_000 }
        }
    );
    assert!(
        matches!(&draft.action, Action::StartThread { template } if template.brief == "Look at the failing checks")
    );
    // A refusal keeps the editor with the reason; an answer closes it.
    answer(
        &mut rt,
        save,
        Err(RpcError::new(
            ftll_protocol::ErrorCode::BadRequest,
            "no such project p-ftll",
        )),
    );
    assert!(rt.find("automation-error").is_some());
    press(&mut rt, "automation-save");
    let (save, _) = recorder.automation().last().cloned().unwrap();
    answer(
        &mut rt,
        save,
        Ok(Reply::Automation(auto::Reply::Created {
            automation: "a-1".into(),
            secret: None,
        })),
    );
    assert!(rt.state.hub.automations.editor.is_none());
    press(&mut rt, "automations-close");
    assert!(rt.find("hub-overview").is_some(), "back on the swarm's page");
}

#[test]
fn the_screen_pauses_opens_from_the_palette_and_shows_a_secret_once() {
    let (mut rt, recorder) = runtime(super::scenes::list);
    // Pause shows at a row's end under the pointer, and in its editor for the keyboard.
    assert!(rt.find("automation-pause-a-standup").is_none());
    rt.update(|s: &mut State, _| s.hub.automations.hovered = Some("a-standup".into()));
    step(&mut rt);
    press(&mut rt, "automation-pause-a-standup");
    assert_eq!(
        recorder.last().1,
        Command::Automation(auto::Command::Pause {
            automation: "a-standup".into()
        })
    );
    press(&mut rt, "automation-a-standup");
    press(&mut rt, "automation-pause-a-standup");
    assert_eq!(
        recorder.last().1,
        Command::Automation(auto::Command::Pause {
            automation: "a-standup".into()
        }),
        "the editor's Pause sends the same command"
    );
    // Editing a webhook automation offers a new secret; its answer shows the secret once.
    press(&mut rt, "automation-a-deploy");
    press(&mut rt, "automation-rotate");
    let (rotate, _) = recorder.last();
    answer(
        &mut rt,
        rotate,
        Ok(Reply::Automation(auto::Reply::Created {
            automation: "a-deploy".into(),
            secret: Some("s3cret".into()),
        })),
    );
    assert!(rt.find("automation-secret-value").is_some());
    press(&mut rt, "automation-secret-done");
    assert!(rt.find("automation-secret").is_none());
    // ⌘K's action opens the screen from a thread.
    press(&mut rt, "automations-close");
    assert!(!rt.state.hub.automations.open);
    rt.update(|s: &mut State, tx| {
        let at = crate::keys::find("automations.show").expect("registered");
        s.run_action(at, tx);
    });
    step(&mut rt);
    assert!(rt.find("automations").is_some());
}
