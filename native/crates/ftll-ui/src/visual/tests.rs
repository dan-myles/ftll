//! Agents' visuals in the transcript, driven like a user on a headless runtime.

use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ftll_client::{BlobResult, Outbox, Update};
use ftll_protocol::lane::BlobId;
use ftll_protocol::visual::{Command as VisualCommand, Reply as VisualReply, Source};
use ftll_protocol::{Command, ErrorCode, Reply, RequestId, RpcError, ThreadId};
use rune::{Env, Runtime};

use super::scenes;
use crate::app::{self, State};
use crate::view;

/// The longest a test waits on a background fetch or decode: only a hang gets there.
const WAIT: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Recorder {
    sent: Mutex<Vec<(RequestId, Command)>>,
    blobs: Mutex<Vec<(BlobId, Vec<u8>)>>,
}

impl Outbox for Recorder {
    fn send(&self, command: Command) -> RequestId {
        let mut sent = self.sent.lock().unwrap();
        let id = RequestId(format!("r{}", sent.len() + 1));
        sent.push((id.clone(), command));
        id
    }

    fn watch(&self, _: ThreadId) {}

    fn unwatch(&self, _: ThreadId) {}

    fn get_blob(&self, blob: BlobId) -> Option<BlobResult<Vec<u8>>> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let bytes = self
            .blobs
            .lock()
            .unwrap()
            .iter()
            .find(|(b, _)| *b == blob)
            .map(|(_, b)| b.clone());
        let _ = tx.send(bytes.ok_or_else(|| RpcError::new(ErrorCode::NotFound, "no such blob")));
        Some(rx)
    }
}

impl Recorder {
    /// The render commands sent since the last call, with their ids.
    fn renders(&self) -> Vec<(RequestId, Source, bool, u32)> {
        let sent = std::mem::take(&mut *self.sent.lock().unwrap());
        sent.into_iter()
            .filter_map(|(id, c)| match c {
                Command::Visual(VisualCommand::Render {
                    source,
                    dark,
                    width,
                    retry,
                }) => {
                    assert!(!retry, "a redraw should never force a retry");
                    Some((id, source, dark, width))
                }
                _ => None,
            })
            .collect()
    }

    fn retry(&self, expected: &Source) -> RequestId {
        let mut sent = std::mem::take(&mut *self.sent.lock().unwrap());
        assert_eq!(sent.len(), 1, "only the explicit retry should be sent");
        let (id, command) = sent.remove(0);
        assert_eq!(
            command,
            Command::Visual(VisualCommand::Render {
                source: expected.clone(),
                dark: true,
                width: 760,
                retry: true,
            })
        );
        id
    }

    fn opens(&self) -> Vec<(RequestId, bool)> {
        let sent = std::mem::take(&mut *self.sent.lock().unwrap());
        sent.into_iter()
            .filter_map(|(id, c)| match c {
                Command::Visual(VisualCommand::Open { dark, .. }) => Some((id, dark)),
                _ => None,
            })
            .collect()
    }
}

/// A runtime on `scene`, its outbox recording, and a channel the visuals' background work wakes.
fn runtime(scene: fn(&mut State)) -> (Runtime<State>, Arc<Recorder>, Receiver<()>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    scene(&mut state);
    state.outbox = Some(recorder.clone());
    let (woke, wakes) = channel();
    let woke = Mutex::new(woke);
    let waker: rune::Waker = Arc::new(move || {
        let _ = woke.lock().unwrap().send(());
    });
    state
        .visuals
        .set_cache(rune::ImageCache::new(waker.clone()), waker);
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    // Tall enough that every card is on screen, actions included.
    let mut rt = Runtime::new(state, view, (1180.0, 1600.0), env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    (rt, recorder, wakes)
}

fn step(rt: &mut Runtime<State>) {
    rt.frame(1.0 / 60.0);
}

/// Frames until `key` is on screen, waiting on the visuals' wakes between them.
fn until_shown(rt: &mut Runtime<State>, wakes: &Receiver<()>, key: &str) {
    for _ in 0..8 {
        step(rt);
        if rt.find(key).is_some() {
            return;
        }
        wakes
            .recv_timeout(WAIT)
            .expect("a fetch or a decode never finished");
    }
    panic!("{key} never showed");
}

/// The commander's answer to render request `id`: a PNG stored as a blob.
fn rendered(rt: &mut Runtime<State>, recorder: &Recorder, id: RequestId, bytes: &[u8]) {
    let blob = ftll_client::blob_id(bytes);
    recorder
        .blobs
        .lock()
        .unwrap()
        .push((blob.clone(), bytes.to_vec()));
    let reply = Reply::Visual(VisualReply::Rendered {
        blob,
        width: 1360,
        height: 760,
        scale: 2.0,
        cut: false,
    });
    rt.update(move |s, _| s.apply(Update::Replied { request: id, reply }));
}

const DARK: &[u8] = include_bytes!("../../assets/visual/table-dark.png");
const LIGHT: &[u8] = include_bytes!("../../assets/visual/table-light.png");

fn html_visual(s: &mut State) {
    scenes::html(s);
    // As the app starts: nothing rendered yet.
    s.visuals = Default::default();
}

#[test]
fn a_posted_visual_renders_at_its_width_and_again_when_the_theme_flips() {
    let (mut rt, recorder, wakes) = runtime(html_visual);
    // The card holds a placeholder and asks the commander for the dark render at its width.
    assert!(
        rt.find("visual-v1").is_some(),
        "the call is drawn as a card, not a tool line"
    );
    assert!(rt.find("visual-placeholder").is_some());
    let asked = recorder.renders();
    assert_eq!(asked.len(), 1, "{asked:?}");
    let (id, source, dark, width) = asked[0].clone();
    assert!(dark && width == 760, "{dark} {width}");
    assert_eq!(source.title(), "Release checks");
    step(&mut rt);
    assert!(recorder.renders().is_empty(), "a render is asked for once");

    rendered(&mut rt, &recorder, id, DARK);
    until_shown(&mut rt, &wakes, "visual-picture-v1");

    assert!(rt.find("byline-row-v1").is_some());
    rt.click("visual-open-v1");
    step(&mut rt);
    assert!(matches!(recorder.opens().as_slice(), [(_, true)]));

    // The theme flips: the light render is asked for; the dark one isn't drawn meanwhile.
    rt.set_system_dark(false);
    // One frame draws the card in the new theme, the next asks for what it wants.
    step(&mut rt);
    step(&mut rt);
    let asked = recorder.renders();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(!asked[0].2, "the light theme");
    assert!(rt.find("visual-placeholder").is_some());
    let light = asked[0].0.clone();
    rendered(&mut rt, &recorder, light, LIGHT);
    until_shown(&mut rt, &wakes, "visual-picture-v1");

    // A failed render offers the source without opening it over the conversation.
    rt.set_system_dark(true);
    rt.update(|s, _| s.visuals.forget());
    step(&mut rt);
    step(&mut rt);
    let (id, ..) = recorder.renders().remove(0);
    let error = RpcError::new(
        ErrorCode::BadRequest,
        "the HTML has 20001 elements; the most is 20000",
    );
    rt.update(move |s, _| {
        s.apply(Update::Failed {
            request: id,
            command: None,
            error,
        })
    });
    step(&mut rt);
    assert!(rt.find("visual-failed-v1").is_some());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref().is_some_and(|t| t.contains("20001 elements")))
    );
    assert!(rt.state.store.last_error.is_none());
    assert!(rt.find("visual-code-v1").is_none());
    rt.click("visual-source-v1");
    step(&mut rt);
    assert!(rt.find("visual-code-v1").is_some());
    rt.click("visual-source-v1");
    step(&mut rt);
    assert!(rt.find("visual-code-v1").is_none());
    rt.click("visual-copy-v1");
    step(&mut rt);
    let copied = rt
        .take_copy_request()
        .expect("Copy source still works while folded");
    assert_eq!(copied.content().text(), scenes::TABLE_HTML);

    rt.set_system_reduced_motion(true);
    rt.click("visual-source-v1");
    step(&mut rt);
    assert!(recorder.renders().is_empty(), "opening source must not retry");
    rt.click("visual-retry-v1");
    step(&mut rt);
    assert!(rt.find("visual-placeholder").is_some());
    assert!(rt.find("visual-retry-v1").is_none());
    let retry = recorder.retry(&source);
    rt.update(move |s, _| {
        s.apply(Update::Failed {
            request: retry,
            command: None,
            error: RpcError::new(ErrorCode::BadRequest, "Storage unavailable"),
        })
    });
    step(&mut rt);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Storage unavailable"))
    );
    assert!(rt.find("visual-code-v1").is_some());
    rt.click("visual-retry-v1");
    step(&mut rt);
    rendered(&mut rt, &recorder, recorder.retry(&source), DARK);
    until_shown(&mut rt, &wakes, "visual-picture-v1");
    assert!(rt.find("visual-failed-v1").is_none());
    rt.click("visual-source-v1");
    step(&mut rt);
    assert!(rt.find("visual-code-v1").is_none());
}

#[test]
fn a_chart_draws_natively_and_its_actions_copy_expand_and_open() {
    let (mut rt, recorder, _wakes) = runtime(scenes::chart);
    assert!(rt.find("chart-v1").is_some() && rt.find("chart-v2").is_some());
    assert!(recorder.renders().is_empty(), "a chart needs no render to show");
    // Its axis and legend are text a reader (and find) can see.
    for words in ["Before", "After", "stylo", "40 s"] {
        assert!(
            rt.elements().iter().any(|e| e.text.as_deref() == Some(words)),
            "{words}"
        );
    }

    rt.click("visual-copy-v1");
    step(&mut rt);
    let copied = rt.take_copy_request().expect("Copy source wrote the clipboard");
    assert!(copied.content().text().contains("\"kind\": \"bar\""));

    rt.click("visual-expand-v1");
    step(&mut rt);
    assert!(rt.find("visual-expanded").is_some() && rt.find("chart-v1-expanded").is_some());
    rt.key(rune::KeyEvent {
        key: rune::Key::Escape,
        mods: rune::Mods::default(),
    });
    step(&mut rt);
    assert!(rt.find("visual-expanded").is_none(), "escape closes it");

    rt.click("visual-open-v1");
    step(&mut rt);
    let (id, dark) = recorder.opens().remove(0);
    assert!(dark);
    let url = "http://127.0.0.1:7420/visual/0123".to_owned();
    let reply = Reply::Visual(VisualReply::Link {
        url: url.clone(),
        expires: 1,
    });
    rt.update(move |s, _| s.apply(Update::Replied { request: id, reply }));
    step(&mut rt);
    assert_eq!(rt.take_url_requests(), vec![url]);
}

#[test]
fn expanding_a_diagram_keeps_its_source_and_copies_the_wide_render() {
    let (mut rt, recorder, wakes) = runtime(scenes::diagram);
    rt.set_system_reduced_motion(true);
    step(&mut rt);
    rt.click("visual-source-v1");
    step(&mut rt);
    assert!(rt.find("visual-code-v1").is_some());
    rt.click("visual-expand-v1");
    step(&mut rt);
    step(&mut rt);
    let (request, source, dark, width) = recorder.renders().pop().unwrap();
    assert!(matches!(source, Source::Html { html, .. } if html == scenes::FLOW_HTML));
    assert!(dark && width > 760);
    assert!(rt.find("visual-wide-picture").is_some());
    assert!(rt.find("visual-wide-code").is_none());
    rt.click("visual-wide-source");
    step(&mut rt);
    assert!(rt.find("visual-wide-code").is_some());
    rt.click("visual-wide-copy");
    step(&mut rt);
    assert_eq!(
        rt.take_copy_request().unwrap().content().text(),
        scenes::FLOW_HTML
    );
    rt.click("visual-copy-image");
    step(&mut rt);
    assert!(
        rt.take_copy_request().is_none(),
        "the inline preview is still showing"
    );
    let png = include_bytes!("../../assets/visual/flow-dark.png");
    rendered(&mut rt, &recorder, request, png);
    for _ in 0..8 {
        step(&mut rt);
        if let Some(copy) = rt.take_copy_request() {
            assert_eq!(copy.content().image().unwrap().png(), png);
            rt.click("visual-close");
            step(&mut rt);
            assert!(rt.find("visual-expanded").is_none());
            assert!(rt.find("visual-code-v1").is_some());
            return;
        }
        wakes.recv_timeout(WAIT).expect("wide render never arrived");
    }
    panic!("no image reached the clipboard");
}

#[test]
fn complete_counts_sum_both_series_but_a_gap_keeps_the_full_chart() {
    use crate::thread::scenes::Script;
    use ftll_protocol::{ItemStatus, RunStatus};
    use serde_json::json;

    let (rt, _, _) = runtime(|s| {
        let counts = |middle| {
            scenes::visual(json!({"action": "chart", "title": "Requests", "spec": {
                "kind": "bar", "stacked": true,
                "x": {"categories": ["April", "May", "June"]}, "y": {"label": "Total"},
                "series": [{"name": "Local", "values": [1, middle, 7]},
                           {"name": "Remote", "values": [0, 3, 2]}]
            }}))
        };
        Script::default()
            .run("r1", RunStatus::Completed)
            .item("complete", ItemStatus::Completed, counts(Some(4)))
            .item("gap", ItemStatus::Completed, counts(None))
            .apply(s, "Requests");
    });
    assert!(rt.find("visual-totals-complete").is_some());
    for value in ["17", "12", "5"] {
        assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some(value)));
    }
    assert!(rt.find("chart-gap").is_some());
    assert!(rt.find("visual-totals-gap").is_none());
}
