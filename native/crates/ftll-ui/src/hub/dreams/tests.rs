//! Dreams driven as a person would: a dream's card drifts while it runs and settles in place when
//! it ends, stays for that visit and leaves on the next; "Dream now" and "Revert this run" ask the
//! commander, and a refusal says why.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Update};
use ftll_protocol::hub::dream as wire;
use ftll_protocol::{Command, Delivery, ErrorCode, RequestId, RpcError, ThreadId};
use rune::{Env, Runtime};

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

/// The last dream command sent, and its id.
fn last_dream(recorder: &Recorder) -> (RequestId, wire::Command) {
    let sent = recorder.0.lock().unwrap();
    sent.iter()
        .enumerate()
        .rev()
        .find_map(|(n, c)| match c {
            Command::Dream(c) => Some((RequestId(format!("r{}", n + 1)), c.clone())),
            _ => None,
        })
        .expect("a dream command was sent")
}

fn refuse(rt: &mut Runtime<State>, request: RequestId, message: &str) {
    let error = RpcError::new(ErrorCode::Conflict, message);
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Failed {
            request,
            command: None,
            error,
        })
    });
    rt.frame(1.0 / 60.0);
}

#[test]
fn a_dream_drifts_settles_in_place_and_its_list_starts_and_reverts_dreams() {
    // Running: the card drifts on the live pacer, the index marks Dreams as running.
    let (mut settings, sent) = runtime(super::scenes::reverted);
    press(&mut settings, "dream-nightly");
    let (request, command) = last_dream(&sent);
    assert!(matches!(command, wire::Command::Configure { config, .. } if !config.nightly && config.idle));
    refuse(&mut settings, request, "Try again.");
    press(&mut settings, "dream-idle");
    assert!(
        matches!(last_dream(&sent).1, wire::Command::Configure { config, .. } if config.nightly && !config.idle)
    );
    let (mut rt, recorder) = runtime(super::scenes::dreaming);
    assert!(
        rt.find("dream-card-7").is_some(),
        "the running dream leads the tab"
    );
    assert!(rt.state.live(), "its band steps on the live pacer");
    press(&mut rt, "dream-7-stop");
    let (_, stop) = last_dream(&recorder);
    assert!(matches!(stop, wire::Command::Stop { project, run: 7 } if project.as_str() == "p-ftll"));
    // It ends: the card settles where it is and the band stops.
    let update = {
        let mut ended = rt.state.store.hubs.hubs[0].clone();
        let run = &mut ended.dream.runs[0];
        run.state = wire::RunState::Finished;
        run.ended = Some(crate::scenes::SCENE_EPOCH);
        for step in &mut run.steps {
            step.state = wire::StepState::Done;
        }
        Update::Stream {
            topic: ftll_client::Topic::Hub,
            item: ftll_protocol::StreamItem::Hub(Box::new(ftll_protocol::hub::Hubs {
                hubs: vec![ended],
                ..Default::default()
            })),
        }
    };
    rt.update(move |s: &mut State, _| s.apply(update));
    rt.frame(1.0 / 60.0);
    assert!(rt.find("dream-card-7").is_some(), "it settles in place");
    assert!(!rt.state.live(), "and the band stops");

    // The list: Dream now asks the commander; a refusal says why.
    let (mut rt, recorder) = runtime(super::scenes::settled);
    press(&mut rt, "memory-dreams");
    press(&mut rt, "dream-now");
    let (start, command) = last_dream(&recorder);
    assert!(matches!(command, wire::Command::Start { .. }), "{command:?}");
    refuse(
        &mut rt,
        start,
        "A dream is running already. It ends by itself; wait for it.",
    );
    assert!(rt.find("dream-error").is_some());
    // Revert this run, refused for a newer edit: the reason shows.
    press(&mut rt, "dream-7-revert");
    let (revert, command) = last_dream(&recorder);
    assert!(
        matches!(command, wire::Command::Revert { run: 7, .. }),
        "{command:?}"
    );
    refuse(
        &mut rt,
        revert,
        "Not reverted: `facts/build.md` (revision 5, by you) changed after this dream.",
    );
    assert!(rt.find("dream-error").is_some());
    assert!(
        rt.state
            .hub
            .dreams
            .error
            .as_deref()
            .is_some_and(|e| e.contains("facts/build.md")),
        "the refusal names the file"
    );
    // The ended dream's card was this visit's; the next visit doesn't show it.
    assert!(rt.find("dream-card-7").is_some());
    press(&mut rt, "panel-tab-swarm-chat");
    press(&mut rt, "panel-tab-swarm-memory");
    assert!(rt.find("dream-card-7").is_none(), "seen once, it leaves");
    press(&mut rt, "dream-7-open");
    assert!(rt.find("dream-7-revert").is_some());
    press(&mut rt, "dream-7-step-facts/build.md");
    assert!(rt.state.hub.memory.history);
    assert_eq!(rt.state.hub.memory.revision, Some(4));
}
