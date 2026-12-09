use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Topic, Update};
use ftll_protocol::{Command, EventRecord, Reply, RequestId, Seq, StreamItem, ThreadId};
use rune::{Env, Runtime, TextEdit};

use crate::app::State;
use crate::scenes;
use crate::view;

#[derive(Default)]
struct Recorder {
    sent: Mutex<Vec<Command>>,
    watched: Mutex<Vec<ThreadId>>,
}

impl Outbox for Recorder {
    fn send(&self, command: Command) -> RequestId {
        let mut sent = self.sent.lock().unwrap();
        sent.push(command);
        RequestId(format!("r{}", sent.len()))
    }

    fn watch(&self, thread: ThreadId) {
        self.watched.lock().unwrap().push(thread);
    }

    fn unwatch(&self, _: ThreadId) {}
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
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), env);
    rt.frame(0.0);
    (rt, recorder)
}

fn press(rt: &mut Runtime<State>, key: &str) {
    rt.click(key);
    rt.frame(1.0 / 60.0);
}

#[test]
fn an_empty_app_says_how_to_start() {
    let (rt, _) = runtime(scenes::empty);
    assert!(rt.find("no-projects").is_some());
    assert!(rt.find("detail").is_some());
    assert!(
        rt.find("browse-project").is_some(),
        "the folder picker is offered"
    );
}

#[test]
fn a_typed_path_adds_a_project() {
    let (mut rt, recorder) = runtime(scenes::empty);
    rt.state.project_path = TextEdit::new("/src/app");
    rt.frame(1.0 / 60.0);
    press(&mut rt, "add-project");
    assert_eq!(
        *recorder.sent.lock().unwrap(),
        [Command::ProjectAdd {
            path: "/src/app".into()
        }]
    );
    assert!(rt.state.project_path.text.is_empty());
}

#[test]
fn new_creates_a_thread_and_its_reply_opens_it() {
    let (mut rt, recorder) = runtime(scenes::projects);
    press(&mut rt, "new-thread-p-site");
    assert_eq!(
        *recorder.sent.lock().unwrap(),
        [Command::ThreadCreate {
            project: "p-site".into(),
            title: None,
            model: None,
            workspace: Default::default(),
        }]
    );
    let thread = rt.state.store.shell.threads[0].clone();
    rt.state.apply(Update::Replied {
        request: "r1".into(),
        reply: Reply::Thread {
            thread: thread.clone(),
        },
    });
    assert_eq!(rt.state.selected, Some(thread.id.clone()));
    assert_eq!(*recorder.watched.lock().unwrap(), [thread.id]);
}

#[test]
fn pressing_a_thread_opens_and_watches_it() {
    let (mut rt, recorder) = runtime(scenes::projects);
    press(&mut rt, "thread-t-sqlite");
    assert_eq!(rt.state.selected, Some("t-sqlite".into()));
    assert_eq!(*recorder.watched.lock().unwrap(), [ThreadId::from("t-sqlite")]);
    assert!(rt.find("thread-title").is_some());
}

#[test]
fn a_running_thread_offers_stop_and_streamed_text_grows_the_reply() {
    let (mut rt, recorder) = runtime(scenes::streaming);
    assert!(rt.find("send").is_none());
    assert!(rt.find("item-i4").is_some(), "the streaming reply is drawn");
    press(&mut rt, "stop");
    assert_eq!(
        *recorder.sent.lock().unwrap(),
        [Command::RunInterrupt {
            thread: "t-stream".into(),
            run: "r1".into(),
        }]
    );

    rt.state.apply(Update::Stream {
        topic: Topic::Thread("t-stream".into()),
        item: StreamItem::Event(EventRecord {
            seq: Seq(10),
            at: 0,
            event: ftll_protocol::Event::ItemTextAppended {
                thread: "t-stream".into(),
                item: "i4".into(),
                text: " the UI redraws at most once a frame.".into(),
            },
        }),
    });
    rt.frame(2.0 / 60.0);
    let reply = &rt.state.thread().unwrap().items[3];
    assert!(
        matches!(&reply.body, ftll_protocol::TurnItemBody::AssistantMessage { text, .. } if text.ends_with("once a frame."))
    );
}

#[test]
fn send_posts_the_composer_text_and_clears_it() {
    let (mut rt, recorder) = runtime(scenes::projects);
    press(&mut rt, "thread-t-sqlite");
    rt.state.composer = TextEdit::new("  Explain the event log  ");
    rt.frame(2.0 / 60.0);
    press(&mut rt, "send");
    assert_eq!(
        *recorder.sent.lock().unwrap(),
        [Command::MessageSend {
            thread: "t-sqlite".into(),
            text: "Explain the event log".into()
        }]
    );
    assert!(rt.state.composer.text.is_empty());
}

#[test]
fn a_wiped_daemon_clears_the_selection() {
    let (mut rt, _) = runtime(scenes::streaming);
    assert!(rt.state.selected.is_some());
    rt.update(|s: &mut State, _| {
        s.apply(Update::Connected {
            machine: "this-mac".into(),
            log: "log_after_wipe".into(),
        })
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.selected, None);
    assert!(rt.state.store.shell.threads.is_empty());
    assert!(
        rt.find("empty").is_some(),
        "the empty state shows instead of a stale thread"
    );
}

// Design hill-climb

#[test]
fn the_add_project_form_opens_from_the_projects_heading() {
    let (mut rt, recorder) = runtime(scenes::projects);
    assert!(
        rt.find("project-path").is_none(),
        "with projects, the form is folded away"
    );
    press(&mut rt, "add-project-open");
    assert!(rt.find("project-path").is_some());
    assert!(rt.find("browse-project").is_some());
    rt.state.project_path = TextEdit::new("/src/more");
    rt.frame(2.0 / 60.0);
    press(&mut rt, "add-project");
    assert_eq!(
        *recorder.sent.lock().unwrap(),
        [Command::ProjectAdd {
            path: "/src/more".into()
        }]
    );
    press(&mut rt, "add-project-open");
    assert!(rt.find("project-path").is_none(), "the same button closes it");
}

#[test]
fn the_panel_toggles_from_the_bar_and_the_keyboard() {
    let mut state = State::default();
    scenes::hill::hill(&mut state);
    let env = rune::Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, view, scenes::hill::WINDOW, env);
    rt.on_key = Some(crate::app::on_key);
    rt.frame(0.0);
    assert!(rt.find("git-panel").is_none(), "closed until asked for");
    press(&mut rt, "panel-toggle");
    assert!(
        rt.find("git-panel").is_some(),
        "the bar's button opens it, docked"
    );
    assert!(rt.find("panel-tab-diff").is_some(), "on the Diff tab");
    press(&mut rt, "panel-tab-terminal");
    assert_eq!(rt.state.git.tab, crate::panel::Tab::Terminal);
    press(&mut rt, "panel-close");
    assert!(rt.find("git-panel").is_none());
    rt.key(rune::KeyEvent {
        key: rune::Key::Command('d'),
        mods: rune::Mods {
            cmd: true,
            ..rune::Mods::default()
        },
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.find("git-panel").is_some(), "⌘D opens it");
    assert_eq!(rt.state.git.tab, crate::panel::Tab::Diff, "on Diff");
}

#[test]
fn the_panel_floats_without_room_to_dock() {
    let mut narrow = Runtime::new(State::default(), view, (900.0, 700.0), rune::Env::default());
    scenes::streaming(&mut narrow.state);
    narrow.state.git.open = true;
    narrow.frame(0.0);
    assert!(
        narrow.find("side-pane").is_none(),
        "no room: it doesn't squeeze the thread"
    );
    assert!(narrow.find("side-overlay").is_some(), "it floats over it instead");
}
