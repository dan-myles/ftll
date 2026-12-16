//! Thread extras driven like a user: the Details tab and its New session, a fork's link back, and
//! an image opened full size at its known size.

use std::sync::{Arc, Mutex};

use ftll_client::Outbox;
use ftll_protocol::{Command, RequestId, ThreadId};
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
    fn watch(&self, _: ThreadId) {}
    fn unwatch(&self, _: ThreadId) {}
}

impl Recorder {
    fn take(&self) -> Vec<Command> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

fn runtime(scene: fn(&mut State)) -> (Runtime<State>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    scene(&mut state);
    state.outbox = Some(recorder.clone());
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    recorder.take();
    (rt, recorder)
}

fn frame(rt: &mut Runtime<State>) {
    rt.frame(1.0 / 60.0);
}

fn press(rt: &mut Runtime<State>, key: &str) {
    rt.update(|_, tx| {
        tx.instant();
        tx.scroll_into_view(key);
    });
    frame(rt);
    rt.click(key);
    frame(rt);
}

#[test]
fn setup_drafts_a_request_for_this_project_and_only_send_starts_it() {
    let (mut rt, sent) = runtime(crate::details::scenes::setup);
    rt.state.composer.set_draft("Not finished");
    frame(&mut rt);
    press(&mut rt, "draft-bootstrap");
    assert_eq!(rt.state.composer.draft.text, "Not finished");
    rt.state.composer.set_draft("");
    frame(&mut rt);
    press(&mut rt, "draft-bootstrap");
    assert!(rt.state.composer.draft.text.contains("bootstrap_project"));
    assert!(
        !sent
            .take()
            .iter()
            .any(|c| matches!(c, Command::MessageSend { .. }))
    );
    rt.key(rune::KeyEvent {
        key: rune::Key::Text(" One task only.".into()),
        mods: Default::default(),
    });
    frame(&mut rt);
    press(&mut rt, "send");
    assert!(sent.take().iter().any(|c| matches!(c,
        Command::MessageSend { thread, text, .. } if thread.as_str() == "t-stream" && text.contains("setup-t-stream") && text.contains("One task only.")
    )));
}

#[test]
fn docked_details_keeps_permissions_and_send_beside_the_model() {
    let mut state = State::default();
    crate::details::scenes::details(&mut state);
    let window = (1200., 800.);
    assert!(state.git_panel_width(window) > 0.);
    let mut rt = Runtime::new(
        state,
        view,
        window,
        Env {
            system_dark: true,
            scale: 2.,
        },
    );
    rt.frame(0.);
    rt.settle_all();
    let rect = |key| rt.presented(key).unwrap().0;
    let [_, y, _, height] = rect("model-chip");
    for key in ["attach", "runtime-mode", "send"] {
        let [_, top, _, h] = rect(key);
        assert!((top + h / 2. - y - height / 2.).abs() < 1., "{key} left the row");
    }
    let shield = rect("runtime-mode");
    assert_eq!(shield[2], crate::theme::size::PILL);
    assert!(rt.find("mode-warning").is_none());
    // A confirmed change adds a mark inside the same hit target.
    rt.update(|s, _| {
        let id = s.selected.as_ref().unwrap();
        s.store.threads.get_mut(id).unwrap().thread.runtime_mode = ftll_protocol::RuntimeMode::FullAccess;
    });
    rt.frame(1. / 120.);
    assert!(rt.find("mode-warning").is_some());
    assert_eq!(rt.presented("runtime-mode").unwrap().0, shield);
    press(&mut rt, "runtime-mode");
    assert!(rt.find("runtime-mode-menu").is_some());
}

#[test]
fn details_and_plan_read_the_selected_threads_snapshot() {
    let (mut rt, _) = runtime(crate::details::scenes::details);
    for fact in ["46.5k of 200k", "$0.25", "studio", "explore · Done in 1.4s"] {
        assert!(
            rt.elements().iter().any(|e| e.text.as_deref() == Some(fact)),
            "missing {fact}"
        );
    }
    rt.update(|s, _| s.git.tab = crate::git::Tab::Plan);
    frame(&mut rt);
    let tree = rt.elements();
    assert!(
        tree.iter()
            .any(|e| e.key.as_deref() == Some("plan-progress") && e.label.as_deref() == Some("1 of 3"))
    );
    assert!(tree.iter().any(|e| e.text.as_deref() == Some("In progress")));
}

#[test]
fn details_starts_a_fresh_session_once() {
    let (mut rt, sent) = runtime(crate::details::scenes::fork_link);
    // Details' New session is the composer's `/clear`: one request however often it's pressed
    // before the answer.
    rt.update(|s: &mut State, tx| {
        s.run_action(crate::keys::find("thread.details").unwrap(), tx);
    });
    frame(&mut rt);
    press(&mut rt, "details-new-session");
    press(&mut rt, "details-new-session");
    let asked = sent.take();
    assert!(
        matches!(&asked[..], [Command::ThreadClear { thread }] if thread.as_str() == "t-stream"),
        "{asked:?}"
    );
}

#[test]
fn details_open_from_the_keys_and_a_forks_link_opens_where_it_came_from() {
    let (mut rt, sent) = runtime(crate::details::scenes::fork_link);
    rt.update(|s: &mut State, tx| {
        s.run_action(crate::keys::find("thread.details").unwrap(), tx);
    });
    frame(&mut rt);
    assert_eq!(rt.state.git.tab, crate::git::Tab::Details);
    assert!(rt.find("details-origin").is_some());
    assert!(rt.find("details-new-session").is_some());

    // The source is gone from this machine's threads: it says so rather than open nothing.
    press(&mut rt, "fork-origin-link");
    assert_eq!(rt.state.selected, Some("t-stream".into()));
    assert!(rt.state.notice.as_deref().is_some_and(|n| n.contains("is gone")));

    // Once it is there, the link opens it at the response the fork was made from.
    let source = rt
        .state
        .store
        .shell
        .threads
        .iter()
        .find(|t| t.id.as_str() != "t-stream")
        .map(|t| t.id.clone());
    let source = source.expect("another thread");
    let to = source.clone();
    rt.update(move |s: &mut State, _| {
        let view = s.store.threads.get_mut(&"t-stream".into()).unwrap();
        view.thread.forked_from.as_mut().unwrap().thread = to.clone();
    });
    frame(&mut rt);
    press(&mut rt, "details-origin");
    assert_eq!(rt.state.selected, Some(source.clone()));
    assert!(
        rt.state
            .search_ui
            .reveal
            .as_ref()
            .is_some_and(|r| r.thread == source && r.item.as_str() == "a1")
    );
    assert!(
        sent.take()
            .iter()
            .all(|c| !matches!(c, Command::ThreadClear { .. }))
    );
}

#[test]
fn an_image_opens_full_size_at_its_known_size_and_closes() {
    let (mut rt, _) = runtime(crate::thread::scenes::images);
    // Its header said 64 by 32: the thumbnail is laid out twice as wide as tall before it decodes.
    assert_eq!(crate::thread::images::thumb_box(Some([64, 32])), (224.0, 112.0));
    assert_eq!(crate::thread::images::thumb_box(None), (112.0, 112.0));
    assert!(rt.find("thumb-i1-0").is_some(), "a thumbnail");
    press(&mut rt, "thumb-i1-0");
    assert!(rt.state.transcript.zoomed.is_some());
    assert!(rt.find("image-zoom").is_some());
    press(&mut rt, "image-close");
    assert!(rt.state.transcript.zoomed.is_none());
}

#[test]
fn the_viewer_moves_between_pictures_in_the_same_message() {
    let (mut rt, _) = runtime(crate::thread::scenes::sent_images);
    let settle = |rt: &mut Runtime<State>| {
        rt.state.transcript.images.wait();
        rt.settle_all();
        frame(rt);
    };
    press(&mut rt, "thumb-u1-0");
    settle(&mut rt);
    assert_eq!(rt.presented("zoomed-image").unwrap().0[2..], [128., 128.]);
    press(&mut rt, "image-scale");
    settle(&mut rt);
    assert_eq!(rt.presented("zoomed-image").unwrap().0[2..], [256., 256.]);
    press(&mut rt, "image-next");
    settle(&mut rt);
    assert_eq!(rt.presented("zoomed-image").unwrap().0[2..], [128., 128.]);
    assert_eq!(rt.state.transcript.zoomed.as_deref(), Some("sent:u1:1"));
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("after.png"))
    );
    press(&mut rt, "image-previous");
    assert_eq!(rt.state.transcript.zoomed.as_deref(), Some("sent:u1:0"));
    settle(&mut rt);
    let (x, y) = rt.find("zoomed-image").unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    frame(&mut rt);
    let menu = rt.popup_menu().expect("native image menu");
    for id in ["save-image-as", "copy-image"] {
        assert!(
            menu.entries()
                .iter()
                .any(|entry| matches!(entry, rune::PopupEntry::Item(i) if i.id() == id && i.is_enabled())),
            "{id}"
        );
    }
}
