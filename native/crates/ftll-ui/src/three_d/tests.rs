//! The 3D tab, driven as a person would: it appears once the agent used `ftll_3d`, watches the
//! scene only while it is on screen, shows frames as they come, turns the camera on a drag, and
//! steps through the filmstrip without touching the agent's scene.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, StageEvent, StageHandle};
use ftll_protocol::scene::{FrameHead, Quality, Stage, Take, Up};
use ftll_protocol::{Command, Delivery, ItemStatus, RequestId, ThreadId, TurnItem, TurnItemBody};
use rune::{Env, Runtime};
use tokio::sync::mpsc;

use super::scenes;
use crate::app::{self, State};
use crate::view;

/// An outbox that hands the tab a stage it feeds by hand, and keeps what the tab sends up.
#[derive(Default)]
struct Stages {
    feed: Mutex<Option<mpsc::Sender<StageEvent>>>,
    ups: Mutex<Option<mpsc::UnboundedReceiver<Up>>>,
    watched: Mutex<Vec<ThreadId>>,
}

impl Outbox for Stages {
    fn send(&self, _: Command) -> RequestId {
        RequestId("r".into())
    }

    fn resend(&self, _: RequestId, _: Command, _: Delivery) {}

    fn watch(&self, _: ThreadId) {}

    fn unwatch(&self, _: ThreadId) {}

    fn stage(&self, thread: ThreadId) -> Option<(StageHandle, ftll_client::StageEvents)> {
        let (handle, ups) = StageHandle::channel();
        let (feed, events) = mpsc::channel(ftll_client::stage::EVENTS);
        *self.feed.lock().unwrap() = Some(feed);
        *self.ups.lock().unwrap() = Some(ups);
        self.watched.lock().unwrap().push(thread);
        Some((handle, events))
    }
}

impl Stages {
    fn feed(&self, event: StageEvent) {
        let feed = self.feed.lock().unwrap().clone().expect("the tab is watching");
        feed.blocking_send(event).unwrap();
    }

    fn sent(&self) -> Vec<Up> {
        let mut ups = self.ups.lock().unwrap();
        let mut sent = Vec::new();
        if let Some(ups) = ups.as_mut() {
            while let Ok(up) = ups.try_recv() {
                sent.push(up);
            }
        }
        sent
    }
}

fn runtime(state: State) -> Runtime<State> {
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
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    rt
}

fn press(rt: &mut Runtime<State>, key: &str) {
    assert!(rt.find(key).is_some(), "{key} is on screen");
    rt.click(key);
    rt.frame(1.0 / 60.0);
}

/// Waits for what the stage thread and the image decoder hand the window, a frame at a time,
/// with a limit only a hang reaches.
fn settle(rt: &mut Runtime<State>, until: impl Fn(&State) -> bool) {
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while std::time::Instant::now() < limit {
        rt.frame(1.0 / 60.0);
        if until(&rt.state) {
            return;
        }
        std::thread::yield_now();
    }
    panic!("the 3D tab never got there");
}

#[test]
fn the_filmstrip_steps_through_takes_and_back_to_the_newest() {
    let mut state = State::default();
    scenes::built(&mut state);
    let mut rt = runtime(state);
    assert!(rt.find("panel-tab-3d").is_some(), "the thread has a 3D tab");
    rt.frame(1.0);
    assert!(
        rt.find("scene-hint").is_some(),
        "the drag hint shows before the first drag"
    );
    press(&mut rt, "scene-thumb-4");
    assert_eq!(rt.state.three_d.watch.as_ref().unwrap().picked, Some(4));
    rt.update(|s, _| scenes::next_take(s));
    rt.frame(1. / 60.);
    assert!(
        rt.find("scene-caption-4-7").is_some(),
        "the pick stays as a new frame arrives"
    );
    press(&mut rt, "scene-live");
    assert!(rt.find("scene-caption-7-7").is_some());
    press(&mut rt, "scene-thumb-4");
    press(&mut rt, "scene-thumb-7");
    rt.frame(1.);
    assert!(
        rt.find("scene-live").is_none(),
        "the newest thumbnail resumes live"
    );
    press(&mut rt, "scene-thumb-4");
    press(&mut rt, "scene-back");
    assert_eq!(rt.state.three_d.watch.as_ref().unwrap().picked, Some(3));
    for _ in 0..8 {
        press(&mut rt, "scene-forward");
    }
    assert_eq!(
        rt.state.three_d.watch.as_ref().unwrap().picked,
        None,
        "past the last take follows the newest again"
    );
}

#[test]
fn a_watched_scene_shows_frames_turns_on_a_drag_and_stops_when_hidden() {
    let stages = Arc::new(Stages::default());
    let mut state = State::default();
    crate::scenes::streaming(&mut state);
    let thread: ThreadId = "t-stream".into();
    // The agent built a scene: its transcript holds an ftll_3d call.
    let view = state.store.threads.get_mut(&thread).expect("the scene's thread");
    view.items.push(TurnItem {
        id: "i-3d".into(),
        thread: thread.clone(),
        run: Some("r1".into()),
        ordinal: 99,
        status: ItemStatus::Completed,
        body: TurnItemBody::Tool {
            name: super::TOOL.into(),
            input: serde_json::json!({ "action": "run" }),
            output: Some("{}".into()),
            images: Vec::new(),
            metadata: serde_json::Value::Null,
        },
        parent: None,
        started_at: None,
        ended_at: None,
    });
    state.outbox = Some(stages.clone());
    state.toggle_panel(crate::git::Tab::Diff);
    let mut rt = runtime(state);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.find("panel-tab-3d").is_some(),
        "an ftll_3d call gives the thread a 3D tab"
    );
    assert!(
        stages.watched.lock().unwrap().is_empty(),
        "nothing is watched while the tab is hidden"
    );
    press(&mut rt, "panel-tab-3d");
    rt.frame(1.0 / 60.0);
    assert_eq!(
        *stages.watched.lock().unwrap(),
        vec![thread.clone()],
        "showing the tab watches it"
    );
    let first = stages.sent();
    assert!(
        first
            .iter()
            .any(|u| matches!(u, Up::View { width, height } if width == height && *width > 0)),
        "the tab says its frame size: {first:?}"
    );

    stages.feed(StageEvent::Watching);
    stages.feed(StageEvent::Stage(Stage {
        name: None,
        takes: vec![Take {
            n: 2,
            tool: "run".into(),
            summary: "added Rock".into(),
            at: 0,
        }],
        busy: None,
        baku: Some("0.6.1".into()),
    }));
    let png = include_bytes!("../../assets/three_d/take-1.png").to_vec();
    let head = FrameHead {
        take: 2,
        width: 480,
        height: 480,
        yaw: -0.9,
        pitch: 0.42,
        quality: Quality::Final,
        render_ms: 80,
        reframed: false,
    };
    stages.feed(StageEvent::Frame(head, png));
    settle(&mut rt, |s| {
        s.three_d
            .watch
            .as_ref()
            .and_then(|w| w.shown())
            .is_some_and(|f| f.take == 2 && f.image.is_ready())
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.find("scene-take").is_some(), "the take says what it changed");

    // A drag turns the camera: drafts while it moves, a final frame when it ends.
    let (x, y) = rt.find("scene-frame").expect("the frame");
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    for step in 1..=4 {
        rt.pointer_move(x + 20.0 * step as f32, y);
        rt.frame(1.0 / 60.0);
    }
    rt.pointer_up(x + 80.0, y);
    rt.frame(1.0 / 60.0);
    let orbits: Vec<Up> = stages
        .sent()
        .into_iter()
        .filter(|u| matches!(u, Up::Orbit { .. }))
        .collect();
    assert!(orbits.len() >= 2, "{orbits:?}");
    assert!(
        matches!(orbits.last(), Some(Up::Orbit { done: true, .. })),
        "{orbits:?}"
    );
    let watch = rt.state.three_d.watch.as_ref().unwrap();
    assert!(watch.yaw < super::START.0, "dragging right turns the camera");
    assert!(watch.orbited);
    rt.frame(1.0);
    assert!(
        rt.find("scene-hint").is_none(),
        "the hint goes after the first drag"
    );

    rt.wheel_event(rune::WheelEvent::new(0., -120.).at(x, y));
    rt.frame(1. / 60.);
    assert!(rt.state.three_d.watch.as_ref().unwrap().zoom > 1.);
    press(&mut rt, "scene-fit");
    let watch = rt.state.three_d.watch.as_ref().unwrap();
    assert_eq!(watch.zoom, 1.);
    assert!(watch.yaw < super::START.0, "fit keeps the orbit");
    assert!(stages.sent().is_empty(), "zoom stays in the viewer");
    press(&mut rt, "scene-reset");
    assert_eq!(
        stages.sent(),
        [Up::Orbit {
            yaw: super::START.0,
            pitch: super::START.1,
            done: true
        }]
    );

    // Closing the panel drops the watch, which drops the lane.
    rt.update(|s: &mut State, _| s.git.open = false);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.three_d.watch.is_none(), "hidden costs nothing");
}

#[test]
fn a_capable_thread_offers_a_draft_without_starting_a_watch() {
    let mut state = State::default();
    scenes::empty(&mut state);
    state.git.tab = crate::git::Tab::Diff;
    let stages = Arc::new(Stages::default());
    state.outbox = Some(stages.clone());
    state.composer.set_draft("A brass telescope.");
    let mut rt = runtime(state);
    rt.set_system_reduced_motion(true);
    press(&mut rt, "panel-tab-3d");
    assert!(rt.find("scene-empty").is_some());
    press(&mut rt, "scene-ask");
    assert_eq!(
        rt.state.composer.draft.text,
        "A brass telescope.\n\nBuild a 3D scene with Baku."
    );
    assert!(!rt.state.git.open);
    assert!(stages.watched.lock().unwrap().is_empty());
}
