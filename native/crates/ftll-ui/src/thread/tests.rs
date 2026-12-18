//! The transcript driven through Rune's `Runtime`: presses, keys and streaming, the paths users take.

use rune::{Env, Runtime};

use super::Intent;
use super::scenes;
use crate::app::State;
use crate::view;

/// One frame at 60 Hz: `Runtime::frame` takes the time step, not the clock.
const FRAME: f64 = 1.0 / 60.0;

fn runtime(scene: fn(&mut State)) -> Runtime<State> {
    let mut state = State::default();
    scene(&mut state);
    runtime_with(state)
}

fn runtime_with(state: State) -> Runtime<State> {
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), env);
    rt.on_key = Some(crate::app::on_key);
    rt.poll = Some(super::poll);
    rt.frame(0.0);
    rt
}

fn step(rt: &mut Runtime<State>) {
    rt.frame(FRAME);
}

/// A file reference outside the thread's project raises no intent.
#[test]
fn a_link_outside_the_project_opens_nothing() {
    let mut rt = runtime(scenes::diff);
    for url in [
        "/etc/passwd",
        "ftll-file:../../secret.rs",
        "file:///Users/someone/.ssh/id_rsa",
    ] {
        let url = url.to_owned();
        rt.update(move |s, tx| s.open_link(&url, tx));
        step(&mut rt);
        assert!(
            rt.state.transcript.intents.is_empty(),
            "{:?}",
            rt.state.transcript.intents
        );
        assert_eq!(
            rt.state.transcript.toast.as_deref(),
            Some("That file is outside this project")
        );
    }
    rt.update(|s, tx| s.open_link("/Users/you/src/ftll/src/main.rs", tx));
    step(&mut rt);
    assert!(
        matches!(&rt.state.transcript.intents[..], [Intent::OpenFile(file)] if file.path == "src/main.rs"),
        "an absolute path in the project becomes relative to it"
    );
}
