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
    retries: Mutex<usize>,
    pauses: Mutex<usize>,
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

    fn retry_in(&self) -> Option<std::time::Duration> {
        Some(std::time::Duration::from_millis(3150))
    }

    fn pause_connecting(&self) -> bool {
        *self.pauses.lock().unwrap() += 1;
        true
    }

    fn reconnect(&self) -> bool {
        *self.retries.lock().unwrap() += 1;
        true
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
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), env);
    rt.frame(0.0);
    (rt, recorder)
}

fn press(rt: &mut Runtime<State>, key: &str) {
    rt.click(key);
    rt.frame(1.0 / 60.0);
}

fn render_formula_in_another_window() {
    use crate::thread::markdown::Math;
    use crate::thread::scenes::{Script, reply};
    use std::time::{Duration, Instant};

    let (tx, rx) = std::sync::mpsc::channel();
    let mut state = State::default();
    state.transcript.math = rune::Provided::new(Math::with_waker(Arc::new(move || {
        let _ = tx.send(());
    })));
    Script::default()
        .run("r", ftll_protocol::RunStatus::Completed)
        .item(
            "a",
            ftll_protocol::ItemStatus::Completed,
            reply("$$\nx^{239} + 17\n$$"),
        )
        .apply(&mut state, "Formula");
    let mut other = Runtime::new(state, view, (1180., 760.), Env::new(true, 2.));
    other.poll = Some(crate::thread::poll);
    other.frame(0.);
    assert!(other.find("math").is_none());
    let limit = Instant::now() + Duration::from_secs(60);
    while other.find("math").is_none() {
        rx.recv_timeout(limit.saturating_duration_since(Instant::now()))
            .expect("formula never appeared");
        other.frame(1. / 60.);
    }
}

#[test]
fn mounted_sheets_rest_and_release_the_blur_when_hidden_or_closed() {
    use crate::captains::swarm;
    use crate::git::{actions_scenes, actions_view};
    use crate::{files, settings};

    let settle = |rt: &mut Runtime<State>| {
        for _ in 0..90 {
            rt.frame(1. / 60.);
        }
    };
    for (scene, glass) in [
        (
            actions_scenes::create_pr as fn(&mut State),
            actions_view::SHEET_GLASS,
        ),
        (swarm::scenes::repositories, swarm::start::GLASS),
        (files::scenes::open_in, files::view::OPEN_IN_GLASS),
        (files::scenes::goto, files::goto::GLASS),
        (settings::scenes::accounts_manage, settings::view::SETTINGS_GLASS),
    ] {
        let (mut rt, _) = runtime(scene);
        rt.poll = Some(crate::app::poll);
        rt.on_key = Some(crate::app::on_key);
        rt.set_system_reduced_motion(true);
        rt.check_live_only(false);
        settle(&mut rt);
        assert_eq!(rt.state.appearance.blur.holder(), Some(glass));
        let commits = rt.stats.commits;
        if glass == swarm::start::GLASS {
            // A formula finishing in another window bumps Rune's process-wide
            // math generation. Only the window that drew it needs a commit.
            render_formula_in_another_window();
        }
        for _ in 0..10 {
            rt.frame(1. / 60.);
        }
        assert_eq!(rt.stats.commits, commits, "{glass} rebuilt at rest");

        if glass == actions_view::SHEET_GLASS {
            // Settings hides the sheet without discarding the draft.
            rt.update(|s, _| s.sidebar.settings = true);
            settle(&mut rt);
            assert!(rt.state.git.actions.sheet.is_some());
            assert_eq!(rt.state.appearance.blur.holder(), None);
            rt.update(|s, _| s.sidebar.settings = false);
            settle(&mut rt);
            assert_eq!(rt.state.appearance.blur.holder(), Some(glass));
        }
        // A refreshed list can take away the editors or the managed login
        // without an explicit dismissal.
        match glass {
            files::view::OPEN_IN_GLASS => rt.update(|s, _| s.files.editors = None),
            settings::view::SETTINGS_GLASS => rt.update(|s, _| s.settings.accounts.list = Some(Vec::new())),
            files::goto::GLASS => {
                rt.key(rune::KeyEvent {
                    key: rune::Key::Escape,
                    mods: rune::Mods::default(),
                });
            }
            swarm::start::GLASS => press(&mut rt, "batch-start-close"),
            _ => press(&mut rt, "git-sheet-cancel"),
        }
        settle(&mut rt);
        assert!(rt.find(glass).is_none(), "{glass} still open");
        assert_eq!(rt.state.appearance.blur.holder(), None);
    }
}

#[test]
fn an_empty_app_says_how_to_start() {
    let (mut rt, _) = runtime(scenes::empty);
    assert!(rt.find("no-projects").is_some());
    assert!(rt.find("detail").is_some());
    assert!(
        rt.find("add-project").is_some(),
        "the + beside Threads adds a project"
    );
    press(&mut rt, "empty-create");
    assert!(rt.find("new-project").is_some());
}

#[test]
fn cancelling_first_contact_keeps_the_target_until_retry() {
    let (mut rt, recorder) = runtime(|s| {
        scenes::states::connecting(s);
        s.first_contact = crate::home::FirstContact::New;
    });
    rt.poll = Some(crate::app::poll);
    rt.frame(0.);
    press(&mut rt, "cancel-connection");
    assert_eq!(*recorder.pauses.lock().unwrap(), 1);
    rt.update(|s, _| s.apply(Update::Connecting));
    rt.frame(10.);
    assert!(rt.find("contact-paused").is_some());
    assert_eq!(
        crate::machines::remote_commander(&rt.state).as_deref(),
        Some("Iris")
    );
    press(&mut rt, "retry-commander");
    assert_eq!(*recorder.retries.lock().unwrap(), 1);
    assert!(rt.find("cancel-connection").is_some());
    rt.update(|s, _| scenes::connected(s));
    rt.frame(0.);
    assert!(rt.find("cancel-connection").is_none());
}

#[test]
fn a_pending_snapshot_never_offers_an_empty_project_list() {
    let (mut rt, recorder) = runtime(|_| {});
    rt.poll = Some(crate::app::poll);
    rt.frame(0.0);
    for step in 0..=6 {
        rt.update(|s, _| s.apply(Update::Connecting));
        rt.frame(1.0);
        assert!(rt.find("first-contact").is_some());
        assert!(rt.find("empty").is_none() && rt.find("empty-browse").is_none());
        assert!(rt.find("add-project").is_none());
        if step < 4 {
            assert!(rt.find("retry-commander").is_none());
        }
    }
    press(&mut rt, "switch-commander");
    assert!(rt.state.machines.connect.is_some());
    rt.update(|s, _| s.close_connect());
    rt.frame(0.0);
    rt.settle_all();
    press(&mut rt, "retry-commander");
    assert_eq!(*recorder.retries.lock().unwrap(), 1);
    assert!(rt.find("retry-commander").is_none());
    rt.update(|s, _| scenes::empty(s));
    rt.frame(0.0);
    rt.settle_all();
    assert!(rt.find("empty-browse").is_some());
    assert!(rt.find("first-contact").is_none());
    assert!(rt.next_wake().is_none());
}

#[test]
fn a_missing_thread_leads_back_to_the_list_without_another_subscription() {
    let (mut rt, recorder) = runtime(scenes::states::thread_unreachable);
    assert!(rt.find("thread-t-sqlite").is_some() && rt.find("retry-load").is_some());
    press(&mut rt, "retry-load");
    let seq = rt.state.store.shell.seq;
    rt.update(|s, _| {
        s.apply(Update::Unavailable {
            topic: Topic::Thread("t-sqlite".into()),
            error: ftll_protocol::RpcError::new(ftll_protocol::ErrorCode::NotFound, "Thread deleted."),
        })
    });
    rt.frame(0.0);
    rt.settle_all();
    assert_eq!(rt.state.store.shell.seq, seq);
    assert!(rt.find("thread-t-sqlite").is_none() && rt.find("thread-t-proto").is_some());
    assert!(rt.find("retry-load").is_none() && rt.find("composer-input").is_none());
    assert!(rt.find("back-to-threads").is_some());
    press(&mut rt, "back-to-threads");
    assert!(rt.find("thread-t-sqlite").is_none());
    assert_eq!(*recorder.watched.lock().unwrap(), [ThreadId::from("t-sqlite")]);
    assert!(rt.state.selected.is_none() && !rt.state.sidebar.closed);
    assert_eq!(rt.state.sidebar.view, crate::sidebar::View::Threads);
}

#[test]
fn a_lost_connection_keeps_the_thread_open_while_retrying() {
    let (mut rt, recorder) = runtime(scenes::states::disconnected);
    assert!(rt.find("retry-connection").is_some());
    assert!(rt.find("connection-error").is_none());
    press(&mut rt, "connection-details");
    assert!(rt.find("connection-error").is_some());
    assert!(
        rt.elements()
            .iter()
            .any(|el| el.text.as_deref() == Some("Retrying in 4 seconds…"))
    );
    rt.update(|s, _| s.apply(Update::Connecting));
    rt.frame(0.);
    assert!(rt.find("connection-error").is_some());
    press(&mut rt, "retry-connection");
    assert_eq!(*recorder.retries.lock().unwrap(), 1);
    assert!(rt.find("transcript").is_some());
    rt.update(|s, _| scenes::connected(s));
    rt.frame(0.);
    assert!(rt.find("retry-connection").is_none());
}

#[test]
fn retry_continues_only_the_failed_turn_and_keeps_the_draft() {
    let (mut rt, recorder) = runtime(scenes::states::details);
    rt.update(|s, _| s.composer.set_draft("Leave this draft alone"));
    rt.frame(0.);
    assert!(recorder.sent.lock().unwrap().is_empty());
    press(&mut rt, "recover-e1");
    assert!(matches!(&recorder.sent.lock().unwrap()[..],
        [Command::ThreadResume { thread, after: 1 }] if thread.as_str() == "t-stream"));
    assert_eq!(rt.state.composer.draft.text, "Leave this draft alone");
}

#[test]
fn a_project_without_threads_opens_its_first_one() {
    let (mut rt, recorder) = runtime(scenes::states::no_threads);
    assert!(rt.find("first-thread").is_some() && rt.find("home-headline").is_none());
    press(&mut rt, "home-new-thread");
    assert!(matches!(&recorder.sent.lock().unwrap()[..],
        [Command::ThreadCreate { project, .. }] if project.0 == "p-ftll"));
}

#[test]
fn an_empty_app_adds_a_repo_not_a_folder() {
    let (mut rt, _) = runtime(scenes::empty);
    press(&mut rt, "empty-browse");
    assert!(rt.state.scripts.clone.is_some(), "the start opens Add a repo");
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
    assert!(
        rt.find("send").is_some(),
        "a running thread offers a follow-up beside Stop"
    );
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
    rt.state.composer.draft = TextEdit::new("  Explain the event log  ");
    rt.frame(2.0 / 60.0);
    press(&mut rt, "send");
    let sent = recorder.sent.lock().unwrap();
    assert_eq!(
        sent.iter()
            .filter(|c| matches!(c, Command::MessageSend { .. }))
            .collect::<Vec<_>>(),
        [&Command::MessageSend {
            thread: "t-sqlite".into(),
            text: "Explain the event log".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        }]
    );
    drop(sent);
    assert!(rt.state.composer.draft.text.is_empty());
}

#[test]
fn a_wiped_daemon_clears_the_selection() {
    let (mut rt, _) = runtime(scenes::streaming);
    assert!(rt.state.selected.is_some());
    rt.update(|s: &mut State, _| {
        s.apply(Update::Connected {
            machine: crate::scenes::EXAMPLE_HOST.into(),
            log: "log_after_wipe".into(),
        })
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.selected, None);
    assert!(rt.state.store.shell.threads.is_empty());
    assert!(rt.find("first-contact").is_some());
    assert!(rt.find("empty").is_none(), "the new log has no snapshot yet");
}

// Design hill-climb

#[test]
fn the_sidebar_has_no_add_project_form() {
    // The + beside Threads opens Add a repo; the sidebar never shows a path field.
    let (rt, _) = runtime(scenes::projects);
    assert!(rt.find("add-project").is_some());
    assert!(rt.find("project-path").is_none());
    assert!(rt.find("add-project-panel").is_none());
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

/// With no thread open the content area is a home: what waits on you first, what runs, the
/// latest, and one New thread; a row opens its thread.
#[test]
fn home_lists_what_waits_and_runs_and_opens_a_thread() {
    let (mut rt, _) = runtime(crate::scenes::hill::home);
    assert!(rt.find("home-new-thread").is_some());
    let y = |rt: &Runtime<State>, key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .map(|e| e.rect[1])
    };
    let (waiting, running, failed, recent) = (
        y(&rt, "home-waiting").expect("what waits on you"),
        y(&rt, "home-running").expect("what runs"),
        y(&rt, "home-failed").expect("what failed"),
        y(&rt, "home-recent").expect("the latest"),
    );
    assert!(
        waiting < running && running < failed && failed < recent,
        "waiting, running, failed, then recent"
    );
    // A failed thread isn't waiting on you: it is listed under Failed, not above Running.
    let wgpu = y(&rt, "home-failed-thread-t-wgpu").expect("the failed thread");
    assert!(failed < wgpu && wgpu < recent);
    assert!(
        rt.find("home-waiting-thread-t-stage").is_some(),
        "the thread that waits for approval"
    );
    // One number: the home's headline, the rail's badge and the dock's badge all count what waits
    // on you (the thread asking for approval and the swarm with an agent asking), not the failure.
    let waits = crate::sidebar::list::waiting_on_you(&rt.state);
    assert_eq!(waits, 2);
    assert_eq!(crate::notify::inbox_count(&rt.state) as usize, waits);
    assert!(
        rt.find("home-swarm-parity").is_some(),
        "the swarm that waits is listed"
    );
    let labelled =
        |rt: &Runtime<State>, label: &str| rt.elements().iter().any(|e| e.label.as_deref() == Some(label));
    assert!(
        labelled(&rt, &format!("Inbox, {waits} waiting")),
        "the rail's badge"
    );
    let headline = |rt: &Runtime<State>| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("home-headline"))
            // Motion (A1): the headline rolls, so its label is the words.
            .and_then(|e| e.text.or(e.label))
    };
    assert_eq!(
        headline(&rt).as_deref(),
        Some(format!("{waits} waiting on you").as_str()),
        "the home's headline"
    );
    press(&mut rt, "home-waiting-thread-t-stage");
    assert_eq!(rt.state.selected, Some("t-stage".into()));
    rt.update(|s, _| s.deselect());
    rt.frame(0.);
    rt.settle_all();
    // A queue snapshot takes over the count without changing the thread list.
    let threads = crate::sidebar::list::index(&rt.state);
    rt.update(|s, _| crate::queue::scenes::swarm_ask(s));
    rt.frame(1.0 / 60.0);
    assert_eq!(headline(&rt).as_deref(), Some("1 waiting on you"));
    assert!(labelled(&rt, "Inbox, 1 waiting"));
    assert!(std::rc::Rc::ptr_eq(
        &threads,
        &crate::sidebar::list::index(&rt.state)
    ));
    rt.settle_all();
    assert!(
        rt.find("home-waiting-thread-t-stage").is_none(),
        "the queue replaces local requests"
    );
    press(&mut rt, "home-review-notice:n:merge");
    assert_eq!(rt.state.queue.open.as_deref(), Some("notice:n:merge"));
    assert_eq!(rt.state.sidebar.view, crate::sidebar::View::Inbox);
    assert!(rt.find("queue-page").is_some());
}

#[test]
fn home_and_inbox_count_the_same_requests_as_the_sidebar() {
    let (mut rt, _) = runtime(scenes::hill::home_review);
    let sidebar = crate::sidebar::list::index(&rt.state);
    let swarms: usize = rt.state.orchestrators.iter().map(|o| o.waiting as usize).sum();
    let waits = sidebar.waiting.len() + swarms;
    assert_eq!(waits, 2);
    assert_eq!(crate::queue::total(&rt.state), Some(waits));
    assert_eq!(crate::notify::inbox_count(&rt.state) as usize, waits);
    let elements = rt.elements();
    let badge = format!("Inbox, {waits} waiting");
    let headline = format!("{waits} decisions need you.");
    assert!(elements.iter().any(|e| e.label.as_ref() == Some(&badge)));
    assert!(elements.iter().any(|e| e.text.as_ref() == Some(&headline)));
    assert!(rt.find("home-review-notice:n:merge").is_some());
    let thread = &rt.state.store.shell.threads[sidebar.waiting[0]];
    let key = format!("approval:{}:per_7", thread.id);
    press(&mut rt, &format!("home-review-{key}"));
    assert_eq!(rt.state.queue.open.as_ref(), Some(&key));
}

#[test]
fn home_shows_activity_from_the_shell_without_opening_transcripts() {
    let (mut rt, recorder) = runtime(scenes::hill::home_review);
    let visible =
        |rt: &Runtime<State>, text: &str| rt.elements().iter().any(|el| el.text.as_deref() == Some(text));
    assert!(visible(&rt, "Reading panel.rs"));
    rt.update(|s, _| {
        s.apply(Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Event(EventRecord {
                seq: Seq(42),
                at: 0,
                event: ftll_protocol::Event::ThreadStatusChanged {
                    thread: "t-hill".into(),
                    status: ftll_protocol::ThreadStatus::Running,
                    activity: Some("Writing layout.rs".into()),
                },
            }),
        });
    });
    rt.frame(1. / 60.);
    rt.settle_all();
    assert!(visible(&rt, "Writing layout.rs"));
    assert!(!visible(&rt, "Reading panel.rs"));
    assert!(recorder.watched.lock().unwrap().is_empty());
}

#[test]
fn new_thread_opens_a_recent_thread_from_its_own_project() {
    let (mut rt, _) = runtime(scenes::hill::new_thread);
    let recent: Vec<_> = rt
        .elements()
        .into_iter()
        .filter_map(|e| e.key)
        .filter(|k| k.starts_with("recent-thread-"))
        .collect();
    assert_eq!(recent.len(), 3);
    assert!(recent.iter().any(|k| k == "recent-thread-t-stage"));
    assert!(
        !recent
            .iter()
            .any(|k| k == "recent-thread-t-atlas" || k == "recent-thread-t-new")
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("ftll / main"))
    );
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|e| e.key.as_deref() == Some("composer-input"))
            .count(),
        1
    );
    rt.update(|s, _| s.composer.set_draft("Add a light theme"));
    rt.frame(0.);
    assert!(rt.find("recent-thread-t-stage").is_none());
    rt.update(|s, _| s.composer.set_draft(""));
    rt.frame(0.);
    press(&mut rt, "recent-thread-t-stage");
    assert_eq!(rt.state.selected, Some("t-stage".into()));
}
