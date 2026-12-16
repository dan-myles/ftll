//! Organize driven like a user: a snooze until a typed time, and a thread's Copy page.

use std::sync::{Arc, Mutex};

use ftll_client::Outbox;
use ftll_protocol::{Command, GitStatus, RequestId, Shelf, ThreadId};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use super::scenes::{NOW, pin_clock};
use crate::app::{self, State};
use crate::{scenes, view};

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
    /// What the sidebar and the dialogs sent, without the composer's catalog fetches.
    fn take(&self) -> Vec<Command> {
        std::mem::take(&mut *self.0.lock().unwrap())
            .into_iter()
            .filter(|c| matches!(c, Command::ThreadShelve { .. }))
            .collect()
    }
}

fn runtime() -> (Runtime<State>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    scenes::sidebar_statuses(&mut state);
    pin_clock(&mut state);
    state.outbox = Some(recorder.clone());
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, view, (1180.0, 1400.0), env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    (rt, recorder)
}

fn press(rt: &mut Runtime<State>, key: &str) {
    rt.click(key);
    rt.frame(1.0 / 60.0);
}

fn key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
}

#[test]
fn a_typed_wake_time_reads_back_as_you_type_and_return_snoozes_until_it() {
    let (mut rt, recorder) = runtime();
    press(&mut rt, "thread-menu-t-idle");
    press(&mut rt, "menu-snooze");
    press(&mut rt, "snooze-custom");
    assert!(
        rt.find("context-menu").is_none(),
        "the menu gave way to the dialog"
    );
    assert!(rt.find("snooze-custom").is_some());

    // Nonsense says what reads, and Return does nothing with it.
    key(&mut rt, Key::Text("someday".into()));
    assert!(rt.find("snooze-custom-error").is_some());
    key(&mut rt, Key::Enter);
    assert!(recorder.take().is_empty());
    assert!(rt.find("snooze-custom").is_some(), "the dialog stays to fix it");

    // Try again selects the invalid text. The next keystrokes replace it.
    press(&mut rt, "snooze-custom-go");
    key(&mut rt, Key::Text("tomorrow 9am".into()));
    let tree = rt.elements();
    for text in ["Saturday, December 12 at 9 AM", "London time"] {
        assert!(tree.iter().any(|e| e.text.as_deref() == Some(text)), "{text}");
    }
    assert!(rt.find("snooze-custom-wakes").is_some());
    assert!(recorder.take().is_empty());
    key(&mut rt, Key::Enter);
    let tomorrow_nine = NOW + 19 * 3_600_000;
    assert_eq!(
        recorder.take(),
        [Command::ThreadShelve {
            thread: "t-idle".into(),
            shelf: Shelf::Snoozed {
                until: Some(tomorrow_nine)
            },
        }]
    );
    assert!(rt.find("snooze-custom").is_none());
    assert!(
        rt.find("toast").is_some(),
        "the snooze offers its undo like a preset"
    );

    // Escape leaves without snoozing.
    press(&mut rt, "thread-menu-t-hero");
    press(&mut rt, "menu-snooze");
    press(&mut rt, "snooze-custom");
    press(&mut rt, "snooze-example-2h");
    key(&mut rt, Key::Escape);
    assert!(rt.find("snooze-custom").is_none());
    assert!(recorder.take().is_empty());
}

#[test]
fn copy_offers_the_link_id_worktree_and_branch() {
    let (mut rt, _) = runtime();
    // The thread works in a worktree on a branch, as its git status says.
    rt.update(|s: &mut State, _| {
        s.store.git.insert(
            "t-idle".into(),
            GitStatus {
                workspace: "/Users/you/.ftll/worktrees/ftll/fix-sidebar".into(),
                worktree: true,
                repo: true,
                branch: Some("ftll/fix-sidebar".into()),
                ..GitStatus::default()
            },
        );
    });
    for (entry, copied) in [
        ("menu-copy-link", "ftll://thread/t-idle"),
        ("menu-copy-id", "t-idle"),
        ("menu-copy-path", "/Users/you/.ftll/worktrees/ftll/fix-sidebar"),
        ("menu-copy-branch", "ftll/fix-sidebar"),
    ] {
        press(&mut rt, "thread-menu-t-idle");
        press(&mut rt, "menu-copy");
        assert!(rt.find("context-menu").is_some(), "Copy opens its page");
        press(&mut rt, entry);
        let write = rt.take_copy_request().expect(entry);
        assert_eq!(write.content().text(), copied, "{entry}");
        assert!(rt.find("context-menu").is_none());
    }
    // A thread whose branch isn't known yet has no Branch, and its path is its project's.
    press(&mut rt, "thread-menu-t-hero");
    press(&mut rt, "menu-copy");
    assert!(rt.find("menu-copy-branch").is_none());
    press(&mut rt, "menu-copy-path");
    assert!(
        rt.take_copy_request()
            .expect("a path")
            .content()
            .text()
            .starts_with("/Users/you/src/")
    );
}

// Deep links (N1)
#[test]
fn a_thread_link_waits_for_the_threads_then_opens_and_a_pairing_link_only_fills_connect() {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    state.outbox = Some(recorder.clone());
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, view, (1180.0, 1400.0), env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);

    // The link that launched the app arrives before the commander's threads.
    rt.update(|s: &mut State, tx| crate::links::on_open_url(s, "ftll://thread/t-idle", tx));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.selected, None);
    rt.update(|s: &mut State, _| scenes::sidebar_statuses(s));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.selected,
        Some("t-idle".into()),
        "it opened once they came"
    );

    // A thread this commander doesn't have says so.
    rt.update(|s: &mut State, tx| crate::links::on_open_url(s, "ftll://thread/thr_gone", tx));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.selected, Some("t-idle".into()));
    assert!(
        rt.state
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("isn't on this construct"))
    );

    // A pairing link fills Connect in and waits for the person.
    let pairing = "ftll://10.0.0.2:7420/#aaaqeayeaudaocajbifqydiob4.a4dqobyha4dqobyha4dqobyha4dqobyha4dqobyha4dqobyha4dq";
    rt.update(move |s: &mut State, tx| crate::links::on_open_url(s, pairing, tx));
    rt.frame(1.0 / 60.0);
    let connect = rt.state.machines.connect.as_ref().expect("Connect opened");
    assert_eq!(connect.link.text, pairing);
    assert_eq!(connect.busy, None, "nothing pairs until Connect is pressed");
    assert!(rt.find("connect-go").is_some());

    // Anything else is refused in words.
    rt.update(|s: &mut State, tx| crate::links::on_open_url(s, "ftll://thread/../../etc/passwd", tx));
    assert_eq!(
        rt.state.notice.as_deref(),
        Some("That thread link is not one FTLL wrote.")
    );
}

#[derive(Default)]
struct Installs(Mutex<u32>);

impl ftll_client::Device for Installs {
    fn read(&self, _: u64, _: std::path::PathBuf, _: ftll_client::Budget) {}
    fn save_prefs(&self, _: String) {}
    fn install_cli(&self) {
        *self.0.lock().unwrap() += 1;
    }
}

#[test]
fn the_palettes_install_asks_the_device_and_says_what_it_did() {
    let (mut rt, _) = runtime();
    let device = Arc::new(Installs::default());
    let held = device.clone();
    rt.update(move |s: &mut State, _| s.device = Some(held.clone()));
    let index = crate::keys::find("cli.install").expect("a palette action");
    rt.update(move |s: &mut State, tx| {
        s.run_action(index, tx);
    });
    assert_eq!(*device.0.lock().unwrap(), 1);
    rt.update(|s: &mut State, _| {
        s.on_device(ftll_client::DeviceEvent::Cli(Ok(
            "Installed the ftll command at /Users/you/.local/bin/ftll. Open a new terminal to use `ftll`."
                .into(),
        )))
    });
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state
            .notice
            .as_deref()
            .is_some_and(|n| n.starts_with("Installed the ftll command"))
    );
}

// Working section (N1)
#[test]
fn working_threads_gather_at_the_top_and_go_back_when_they_stop() {
    use crate::sidebar::layout::{Layout, Of};
    use ftll_client::{Topic, Update};
    use ftll_protocol::{Event, EventRecord, Seq, StreamItem, ThreadStatus};

    fn working(rt: &Runtime<State>) -> Vec<String> {
        let layout = Layout::new(&rt.state.store.shell, &rt.state.sidebar);
        layout
            .groups
            .iter()
            .filter(|g| matches!(g.of, Of::Working))
            .flat_map(|g| g.threads.iter().map(|t| t.id.to_string()))
            .collect()
    }

    let (mut rt, _) = runtime();
    assert!(rt.find("group-working").is_none(), "off by default");
    rt.update(|s: &mut State, _| s.sidebar.working = true);
    rt.frame(1.0 / 60.0);
    assert!(rt.find("group-working").is_some());
    assert_eq!(
        working(&rt),
        ["t-run", "t-rune"],
        "running threads from every project, a waiting one stays"
    );
    assert!(rt.find("row-thread-t-run").is_some());
    // rune's one thread works: its project has nothing left to list, and no header.
    assert!(rt.find("project-header-p-rune").is_none());
    // Rows from several projects say which, only here.
    let projects: Vec<(String, String)> = rt
        .elements()
        .into_iter()
        .filter_map(|e| Some((e.test_id?.strip_prefix("working-project-")?.to_owned(), e.text?)))
        .collect();
    assert_eq!(
        projects,
        [("t-run".into(), "ftll".into()), ("t-rune".into(), "rune".into())]
    );

    // One stops: a shell event, as the list sees it, and it is back in its project.
    rt.update(|s: &mut State, _| {
        s.apply(Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Event(EventRecord {
                seq: Seq(900),
                at: 900,
                event: Event::ThreadStatusChanged {
                    thread: "t-run".into(),
                    status: ThreadStatus::Idle,
                },
            }),
        });
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(working(&rt), ["t-rune"]);
    let index = crate::sidebar::list::index(&rt.state);
    let working_rows: Vec<String> = index.order.iter().map(|t| t.to_string()).collect();
    assert_eq!(
        working_rows.first().map(String::as_str),
        Some("t-rune"),
        "the list itself moved it"
    );

    // One starts waiting on you: it leaves Working for its project. (The kept-list simulation in
    // `sidebar::tests` covers the same move on Q2's keep-the-list path.)
    rt.update(|s: &mut State, _| {
        s.apply(Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Event(EventRecord {
                seq: Seq(901),
                at: 901,
                event: Event::ThreadStatusChanged {
                    thread: "t-rune".into(),
                    status: ThreadStatus::NeedsApproval,
                },
            }),
        });
    });
    rt.frame(1.0 / 60.0);
    assert!(working(&rt).is_empty());
    assert!(
        rt.find("project-header-p-rune").is_some(),
        "back in its project, under its header"
    );
    assert!(
        crate::sidebar::list::index(&rt.state)
            .keys
            .iter()
            .all(|k| k != "row-group-working"),
        "the list dropped the Working section"
    );

    // By time there's no Working section.
    rt.update(|s: &mut State, _| s.sidebar.grouping = crate::sidebar::layout::Grouping::Time);
    rt.frame(1.0 / 60.0);
    assert!(working(&rt).is_empty());
}

// Thread groups (N1)
#[test]
fn a_thread_joins_a_group_from_its_menu_and_the_groups_menu_renames_and_ungroups_it() {
    use crate::sidebar::layout::{Layout, Of};
    use ftll_client::{Topic, Update};
    use ftll_protocol::{Event, EventRecord, Seq, StreamItem};

    let groups = |recorder: &Recorder| -> Vec<(String, Option<String>)> {
        std::mem::take(&mut *recorder.0.lock().unwrap())
            .into_iter()
            .filter_map(|c| match c {
                Command::ThreadGroupSet { thread, group } => Some((thread.to_string(), group)),
                _ => None,
            })
            .collect()
    };
    let set = |rt: &mut Runtime<State>, seq: u64, thread: &str, group: Option<&str>| {
        let (thread, group) = (thread.to_owned(), group.map(str::to_owned));
        rt.update(move |s: &mut State, _| {
            s.apply(Update::Stream {
                topic: Topic::Shell,
                item: StreamItem::Event(EventRecord {
                    seq: Seq(seq),
                    at: 1,
                    event: Event::ThreadGroupSet {
                        thread: thread.as_str().into(),
                        group: group.clone(),
                    },
                }),
            })
        });
        rt.frame(1.0 / 60.0);
    };

    let (mut rt, recorder) = runtime();
    recorder.0.lock().unwrap().clear();
    press(&mut rt, "thread-menu-t-idle");
    press(&mut rt, "menu-group");
    assert!(rt.find("group-dialog").is_some());
    key(&mut rt, Key::Text("  Launch  week".into()));
    key(&mut rt, Key::Enter);
    assert_eq!(groups(&recorder), [("t-idle".into(), Some("Launch week".into()))]);
    assert!(rt.find("group-dialog").is_none());

    // Two projects' threads in it: one group above the projects.
    set(&mut rt, 900, "t-idle", Some("Launch week"));
    set(&mut rt, 901, "t-hero", Some("Launch week"));
    let named: Vec<(String, Vec<String>)> = Layout::new(&rt.state.store.shell, &rt.state.sidebar)
        .groups
        .iter()
        .filter_map(|g| match g.of {
            Of::Named(name) => Some((
                name.to_owned(),
                g.threads.iter().map(|t| t.id.to_string()).collect(),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        named,
        [("Launch week".into(), vec!["t-idle".into(), "t-hero".into()])]
    );
    assert!(rt.find("group-named-launch-week").is_some());

    // Another thread picks the group there is with one press.
    press(&mut rt, "thread-menu-t-run");
    press(&mut rt, "menu-group");
    press(&mut rt, "group-pick-launch-week");
    assert_eq!(groups(&recorder), [("t-run".into(), Some("Launch week".into()))]);

    // The group's menu renames it for every thread in it, and ungroups them.
    press(&mut rt, "group-named-launch-week-menu");
    press(&mut rt, "menu-group-rename");
    key(&mut rt, Key::Text("Release".into()));
    key(&mut rt, Key::Enter);
    let mut renamed = groups(&recorder);
    renamed.sort();
    assert_eq!(
        renamed,
        [
            ("t-hero".into(), Some("Release".into())),
            ("t-idle".into(), Some("Release".into()))
        ]
    );
    press(&mut rt, "group-named-launch-week-menu");
    press(&mut rt, "menu-group-ungroup");
    let mut ungrouped = groups(&recorder);
    ungrouped.sort();
    assert_eq!(ungrouped, [("t-hero".into(), None), ("t-idle".into(), None)]);
}

#[test]
fn import_waits_for_confirmation_and_attaches_the_export_only_to_the_new_draft() {
    let (mut rt, recorder) = runtime();
    let read = super::import::example_read(&mut rt.state);
    rt.frame(0.);
    rt.update(move |s, tx| crate::motion::device(s, read, tx));
    rt.frame(1.0 / 60.0);
    let (entering, opacity) = rt.presented("organize-panel").unwrap();
    assert_eq!(opacity, 1.0, "the transcript must stay behind the preview");
    rt.settle_all();
    rt.frame(0.);
    assert_ne!(rt.presented("organize-panel").unwrap().0, entering);
    let well = rt.presented("session-preview").unwrap().0;
    for (button, page) in [("import-next", 1), ("import-prev", 0)] {
        press(&mut rt, button);
        assert_eq!(rt.presented("session-preview").unwrap().0, well);
        let opacity = rt.presented(&format!("session-preview-{page}")).unwrap().1;
        assert_eq!(opacity, 1.0);
        if page == 1 {
            assert!(
                rt.elements().iter().any(|e| e.path.contains("session-preview-1/")
                    && e.text
                        .as_deref()
                        .is_some_and(|text| text.starts_with("Assistant\nRun 19 "))),
                "the second page starts at a complete speaker label"
            );
        }
    }
    press(&mut rt, "import-cancel");
    assert!(rt.find("import-conversation").is_none());
    rt.update(|s, _| super::import::scene(s));
    rt.frame(1.0 / 60.0);
    press(&mut rt, "import-attach");
    press(&mut rt, "import-save");
    let request = {
        let sent = recorder.0.lock().unwrap();
        let imports: Vec<_> = sent
            .iter()
            .enumerate()
            .filter(|(_, c)| matches!(c, Command::ThreadImport { .. }))
            .collect();
        assert_eq!(imports.len(), 1);
        let (
            idx,
            Command::ThreadImport {
                messages, project, ..
            },
        ) = imports[0]
        else {
            panic!("import")
        };
        assert_eq!(project.as_str(), "p-ftll");
        assert_eq!(messages.len(), 3);
        RequestId(format!("r{}", idx + 1))
    };
    let thread = scenes::thread(
        "imported",
        "p-ftll",
        "Reconnect",
        ftll_protocol::ThreadStatus::Idle,
    );
    rt.state.apply(ftll_client::Update::Replied {
        request,
        reply: ftll_protocol::Reply::Thread { thread },
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.selected, Some("imported".into()));
    assert_eq!(rt.state.composer.attachments[0].name, "conversation.txt");
    assert!(
        !recorder
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|c| matches!(c, Command::MessageSend { .. }))
    );
}

#[test]
fn move_project_waits_for_the_destination_and_preserves_a_draft() {
    let (mut rt, recorder) = runtime();
    rt.update(|s, _| crate::composer::scenes::idle(s));
    rt.frame(1.0 / 60.0);
    press(&mut rt, "thread-menu-t-sqlite");
    press(&mut rt, "menu-move-project");
    assert!(rt.find("relocate-project").is_some());
    assert_eq!(rt.presented("organize-panel").unwrap().1, 1.0);
    assert!(rt.find("relocate-to-p-ftll").is_none());
    press(&mut rt, "relocate-to-p-site");
    key(&mut rt, Key::Escape);
    assert!(rt.find("relocate-project").is_none());
    rt.state.composer.set_draft("Keep this draft");
    for _ in 0..2 {
        rt.update(|s, _| s.choose_project("t-sqlite".into()));
        rt.frame(1.0 / 60.0);
        press(&mut rt, "relocate-to-p-site");
        rt.settle_all();
        let cancel = rt.presented("relocate-cancel").unwrap().0;
        press(&mut rt, "relocate-move");
        if rt.state.organize.relocate.moving() {
            for _ in 0..20 {
                rt.frame(1. / 60.);
                assert_eq!(rt.presented("relocate-cancel").unwrap().0, cancel);
            }
        }
        if !rt.state.composer.draft.text.is_empty() {
            assert_eq!(rt.state.composer.draft.text, "Keep this draft");
            rt.state.composer.set_draft("");
        }
    }
    let sent = recorder.0.lock().unwrap();
    let moves: Vec<_> = sent
        .iter()
        .filter_map(|c| match c {
            Command::ThreadMoveProject { thread, project, .. } => Some((thread.as_str(), project.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(moves, [("t-sqlite", "p-site")]);
    let index = sent
        .iter()
        .position(|c| matches!(c, Command::ThreadMoveProject { .. }))
        .unwrap();
    drop(sent);
    rt.state.apply(ftll_client::Update::Stream {
        topic: ftll_client::Topic::Shell,
        item: ftll_protocol::StreamItem::Event(ftll_protocol::EventRecord {
            seq: ftll_protocol::Seq(10_000),
            at: NOW,
            event: ftll_protocol::Event::ThreadDeleted {
                thread: "t-sqlite".into(),
            },
        }),
    });
    assert!(rt.state.selected.is_none());
    assert!(!rt.state.organize.dialog());
    rt.state.apply(ftll_client::Update::Replied {
        request: RequestId(format!("r{}", index + 1)),
        reply: ftll_protocol::Reply::Thread {
            thread: scenes::thread("moved", "p-site", "Moved", ftll_protocol::ThreadStatus::Idle),
        },
    });
    assert_eq!(rt.state.selected, Some("moved".into()));
}

#[test]
fn folder_import_is_local_until_review_and_cancels_when_the_target_changes() {
    use ftll_client::session_file::{Batch, Conversation, Session, Sessions};
    use ftll_protocol::transcript::{Message, Role};
    use tokio::sync::oneshot;

    #[derive(Default)]
    struct Exports(Mutex<Option<oneshot::Sender<Result<Batch, String>>>>);
    impl ftll_client::Device for Exports {
        fn read(&self, _: u64, _: std::path::PathBuf, _: ftll_client::Budget) {}
        fn save_prefs(&self, _: String) {}
        fn install_cli(&self) {}
        fn sessions(&self, path: std::path::PathBuf) -> Result<Sessions, String> {
            assert_eq!(path, std::path::Path::new("/chosen"));
            let (send, receive) = oneshot::channel();
            *self.0.lock().unwrap() = Some(send);
            Ok(receive)
        }
    }
    let (mut rt, outbox) = runtime();
    let exports = Arc::new(Exports::default());
    let held = exports.clone();
    rt.update(move |s, _| s.device = Some(held));
    let choose = |rt: &mut Runtime<State>| {
        press(rt, "project-menu-p-ftll");
        press(rt, "menu-project-import");
        assert!(rt.find("import-sessions").is_some());
        assert!(rt.file_dialog().is_none(), "no scan at open");
        press(rt, "sessions-folder");
        assert_eq!(rt.file_dialog().unwrap().0, rune::FileDialogKind::Folder);
        rt.resolve_file_dialog(Some("/chosen".into())).unwrap();
        rt.frame(1. / 60.);
        assert!(rt.find("sessions-loading").is_some());
        exports.0.lock().unwrap().take().unwrap()
    };
    let cancelled = choose(&mut rt);
    key(&mut rt, Key::Escape);
    assert!(cancelled.is_closed());
    let stale = choose(&mut rt);
    rt.update(|s, _| s.open_thread("t-idle".into()));
    rt.frame(1. / 60.);
    assert!(stale.is_closed());
    let send = choose(&mut rt);
    let session = |agent, text: &str| Session {
        conversation: Conversation {
            agent,
            path: format!("{agent}.jsonl"),
            messages: vec![Message {
                role: Role::User,
                text: text.into(),
            }],
            shortened: false,
        },
        modified: Some(NOW),
    };
    send.send(Ok(Batch {
        sessions: vec![
            session("Claude Code", "Run the tests"),
            session("Codex", "Check search"),
            session("Codex", "Review diffs"),
        ],
        partial: true,
    }))
    .unwrap();
    rt.frame(1. / 60.);
    assert!(rt.find("sessions-note").is_some());
    press(&mut rt, "sessions-source");
    press(&mut rt, "sessions-source-Codex");
    press(&mut rt, "sessions-project");
    press(&mut rt, "sessions-project-p-site");
    press(&mut rt, "sessions-search");
    key(&mut rt, Key::Text("DIFF".into()));
    assert!(rt.find("session-1").is_none());
    assert!(rt.find("session-2").is_some());
    press(&mut rt, "sessions-source");
    press(&mut rt, "sessions-file");
    assert_eq!(rt.file_dialog().unwrap().0, rune::FileDialogKind::Open);
    rt.resolve_file_dialog(None).unwrap();
    rt.frame(1. / 60.);
    assert!(rt.find("session-1").is_none());
    assert!(rt.find("session-2").is_some());
    key(&mut rt, Key::Enter);
    assert!(rt.find("session-preview").is_some());
    assert!(
        !outbox
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|c| matches!(c, Command::ThreadImport { .. }))
    );
    press(&mut rt, "import-save");
    let commands = outbox.0.lock().unwrap();
    let mut sent = commands.iter().filter_map(|c| match c {
        Command::ThreadImport {
            project, messages, ..
        } => Some((project, messages)),
        _ => None,
    });
    let (project, messages) = sent.next().unwrap();
    assert_eq!(project.as_str(), "p-site");
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].text, "Review diffs");
    assert!(sent.next().is_none());
}
