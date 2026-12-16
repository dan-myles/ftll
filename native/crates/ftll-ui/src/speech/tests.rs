//! Read aloud and dictation through a recording host, pressed as a person would.

use std::sync::Arc;

use rune::{Env, Runtime};

use super::{Recorder, plain};
use crate::app::State;

fn runtime(scene: fn(&mut State)) -> (Runtime<State>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    scene(&mut state);
    state.speech.sink = Some(recorder.clone());
    let mut rt = Runtime::new(state, crate::view, (1180.0, 760.0), Env::new(true, 2.0));
    rt.on_key = Some(crate::app::on_key);
    rt.poll = Some(crate::app::poll);
    rt.frame(0.0);
    (rt, recorder)
}

fn step(rt: &mut Runtime<State>) {
    rt.frame(1.0 / 60.0);
}

#[test]
fn a_reply_is_read_as_words_and_stops_by_a_press_or_its_end() {
    let (mut rt, recorder) = runtime(crate::thread::scenes::diagrams);
    rt.click("read-r1");
    step(&mut rt);
    {
        let spoken = recorder.spoken.lock().unwrap();
        assert_eq!(spoken.len(), 1);
        assert!(
            spoken[0].starts_with(
                "The reconnect path, as the spine runs it:

A code block in mermaid."
            ),
            "{}",
            spoken[0]
        );
        assert!(
            spoken[0].contains("at most tc = 33 ms,") && spoken[0].contains("A formula."),
            "math is said as words: {}",
            spoken[0]
        );
        assert!(
            !spoken[0].contains("flowchart"),
            "a code block is named, not read"
        );
    }
    let label = |rt: &Runtime<State>| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("read-r1"))
            .and_then(|e| e.label)
    };
    assert_eq!(label(&rt).as_deref(), Some("Stop reading"));
    rt.click("reading-pause");
    step(&mut rt);
    assert!(*recorder.paused.lock().unwrap());
    assert!(rt.state.speech.check_at.is_none());
    let held = rt.state.speech.playback.elapsed;
    rt.frame(1.);
    assert_eq!(rt.state.speech.playback.elapsed, held);
    rt.click("reading-speed");
    step(&mut rt);
    assert_eq!(*recorder.rate.lock().unwrap(), Some(225.));
    rt.click("reading-pause");
    step(&mut rt);
    assert!(!*recorder.paused.lock().unwrap());
    assert!(rt.state.speech.check_at.is_some());
    // Pressed again: it stops.
    rt.click("read-r1");
    step(&mut rt);
    assert_eq!(rt.state.speech.reading, None);
    assert_eq!(label(&rt).as_deref(), Some("Read aloud"));
    assert!(rt.state.speech.check_at.is_none());
    // Read again, it ends on its own and the button comes back.
    rt.click("read-r1");
    step(&mut rt);
    assert_eq!(*recorder.rate.lock().unwrap(), Some(180.));
    recorder.finish();
    step(&mut rt);
    assert_eq!(rt.state.speech.reading, None);
    assert_eq!(label(&rt).as_deref(), Some("Read aloud"));
}

#[test]
fn dictate_focuses_the_field_then_starts_the_systems_dictation() {
    let (mut rt, recorder) = runtime(crate::thread::scenes::diagrams);
    rt.click("dictate");
    step(&mut rt);
    step(&mut rt);
    assert_eq!(*recorder.dictations.lock().unwrap(), 1);
    let focused = rt.elements().into_iter().find(|e| e.focused).map(|e| e.path);
    assert!(
        focused.is_some_and(|p| p.ends_with("composer-input")),
        "the field has focus"
    );
}

#[test]
fn markdown_reads_as_plain_words() {
    let said = plain(
        crate::theme::Language::English,
        "## Plan\n\nSee [the log](https://x.dev/log) and **this** `fn`.\n\n- [ ] one\n- two\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```rust\nfn main() {}\n```\n> quoted",
    );
    assert_eq!(
        said,
        "Plan\n\nSee the log and this fn.\n\none\ntwo\n\na , b\n1 , 2\n\nA code block in rust.\nquoted"
    );
}
