use ftll_protocol::{ItemStatus, RunOutcome, RunStatus, TurnItemBody};

use super::*;

fn project() -> Project {
    Project {
        id: "p1".into(),
        name: "app".into(),
        path: "/src/app".into(),
        created_at: 0,
        sidebar: Default::default(),
        checkouts: Vec::new(),
        trust: Default::default(),
        git: None,
        remote: None,
        repo: None,
    }
}

fn thread(id: &str) -> Thread {
    Thread {
        group: None,
        id: id.into(),
        project: "p1".into(),
        title: "New thread".into(),
        backend: "opencode".into(),
        model: None,
        variant: None,
        status: ThreadStatus::Idle,
        created_at: 0,
        updated_at: 0,
        sidebar: Default::default(),
        workspace: None,
        pr: None,
        issue: None,
        machine: None,
        runtime_mode: Default::default(),
        grants: Vec::new(),
        project_config: true,
        resume_at: None,
        login: Default::default(),
        activity: None,
        forked_from: None,
    }
}

fn record(seq: u64, event: Event) -> StreamItem {
    StreamItem::Event(EventRecord {
        seq: Seq(seq),
        at: i64::try_from(seq).unwrap(),
        event,
    })
}

fn shell(store: &mut Store, item: StreamItem) {
    store.apply(Update::Stream {
        topic: Topic::Shell,
        item,
    });
}

fn on_thread(store: &mut Store, item: StreamItem) {
    store.apply(Update::Stream {
        topic: Topic::Thread("t1".into()),
        item,
    });
}

fn message(id: &str, ordinal: u64, text: &str, streaming: bool) -> TurnItem {
    TurnItem {
        id: id.into(),
        thread: "t1".into(),
        run: Some("r1".into()),
        ordinal,
        status: if streaming {
            ItemStatus::Running
        } else {
            ItemStatus::Completed
        },
        body: TurnItemBody::AssistantMessage {
            text: text.into(),
            streaming,
        },
        parent: None,
        started_at: None,
        ended_at: None,
    }
}

#[test]
fn the_shell_folds_a_snapshot_then_events_and_moves_active_threads_up() {
    let mut store = Store::default();
    shell(
        &mut store,
        StreamItem::Shell(ShellSnapshot {
            seq: Seq(2),
            projects: vec![project()],
            threads: vec![thread("t1")],
            default_runtime_mode: Default::default(),
            agents: Vec::new(),
        }),
    );
    shell(
        &mut store,
        record(3, Event::ThreadCreated { thread: thread("t2") }),
    );
    assert_eq!(store.shell.threads[0].id, ThreadId::from("t2"));

    let run = Run {
        login: None,
        id: "r1".into(),
        thread: "t1".into(),
        status: RunStatus::Running,
        started_at: 4,
        ended_at: None,
    };
    shell(&mut store, record(4, Event::RunStarted { run }));
    assert_eq!(
        store.shell.threads[0].id,
        ThreadId::from("t1"),
        "activity moves a thread to the top"
    );
    assert_eq!(store.shell.threads[0].status, ThreadStatus::Running);

    shell(
        &mut store,
        record(4, Event::ThreadCreated { thread: thread("t3") }),
    );
    assert_eq!(
        store.shell.threads.len(),
        2,
        "an event at or before the cursor is a duplicate"
    );
    assert_eq!(store.shell.threads_in(&"p1".into()).count(), 2);
    shell(
        &mut store,
        record(5, Event::ThreadCreated { thread: thread("t3") }),
    );
    let activity = Event::ThreadStatusChanged {
        thread: "t1".into(),
        status: ThreadStatus::Running,
        activity: Some("Running cargo test".into()),
    };
    shell(&mut store, record(6, activity.clone()));
    let t = &store.shell.threads[1];
    assert_eq!(t.id, ThreadId::from("t1"));
    assert_eq!(t.updated_at, 4);
    assert_eq!(t.activity.as_deref(), Some("Running cargo test"));
    shell(
        &mut store,
        record(
            7,
            Event::ThreadStatusChanged {
                thread: "t1".into(),
                status: ThreadStatus::NeedsApproval,
                activity: None,
            },
        ),
    );
    shell(&mut store, record(8, activity));
    let t = &store.shell.threads[0];
    assert_eq!(t.status, ThreadStatus::NeedsApproval);
    assert!(t.activity.is_none());
}

#[test]
fn a_thread_folds_streamed_text_into_its_message() {
    let mut store = Store::default();
    on_thread(
        &mut store,
        StreamItem::Thread(ThreadSnapshot {
            seq: Seq(5),
            thread: thread("t1"),
            runs: vec![],
            items: vec![],
            log: None,
            queue: Vec::new(),
            usage: None,
            session_from: None,
            undelivered: Vec::new(),
        }),
    );
    let run = Run {
        login: None,
        id: "r1".into(),
        thread: "t1".into(),
        status: RunStatus::Running,
        started_at: 6,
        ended_at: None,
    };
    on_thread(&mut store, record(6, Event::RunStarted { run }));
    on_thread(
        &mut store,
        record(
            7,
            Event::ItemUpserted {
                item: message("a", 1, "", true),
            },
        ),
    );
    for (seq, text) in [(8, "po"), (9, "ng")] {
        on_thread(
            &mut store,
            record(
                seq,
                Event::ItemTextAppended {
                    thread: "t1".into(),
                    item: "a".into(),
                    text: text.into(),
                },
            ),
        );
    }
    let view = &store.threads[&ThreadId::from("t1")];
    assert!(view.running());
    assert_eq!(view.items, [message("a", 1, "pong", true)]);

    on_thread(
        &mut store,
        record(
            10,
            Event::RunFinished {
                thread: "t1".into(),
                run: "r1".into(),
                outcome: RunOutcome::Completed,
            },
        ),
    );
    let view = &store.threads[&ThreadId::from("t1")];
    assert!(!view.running());
    assert_eq!(view.runs[0].status, RunStatus::Completed);
}

#[test]
fn a_late_item_lands_in_ordinal_order() {
    let mut view = ThreadView::from_snapshot(ThreadSnapshot {
        seq: Seq(0),
        thread: thread("t1"),
        runs: vec![],
        items: vec![message("a", 0, "first", false), message("c", 2, "third", false)],
        log: None,
        queue: Vec::new(),
        usage: None,
        session_from: None,
        undelivered: Vec::new(),
    });
    view.apply(&EventRecord {
        seq: Seq(1),
        at: 1,
        event: Event::ItemUpserted {
            item: message("b", 1, "second", false),
        },
    });
    view.apply(&EventRecord {
        seq: Seq(2),
        at: 2,
        event: Event::ItemTextAppended {
            thread: "t1".into(),
            item: "c".into(),
            text: "!".into(),
        },
    });
    let ids: Vec<&str> = view.items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["a", "b", "c"]);
    assert_eq!(view.items[2], message("c", 2, "third!", false));
}

/// A snapshot's items taken whole (Q2) give the view placing them one by one gives: for items in
/// order, shuffled, with a duplicate id, and with equal ordinals.
#[test]
fn a_snapshot_taken_whole_is_the_snapshot_placed_item_by_item() {
    let snapshot = |items: Vec<TurnItem>| ThreadSnapshot {
        seq: Seq(0),
        thread: thread("t1"),
        runs: vec![],
        items,
        log: None,
        queue: Vec::new(),
        usage: None,
        session_from: None,
        undelivered: Vec::new(),
    };
    let placed = |items: Vec<TurnItem>| {
        let mut view = ThreadView::from_snapshot(snapshot(Vec::new()));
        for item in items {
            view.upsert(item);
        }
        view
    };
    let ordered: Vec<TurnItem> = (0..40)
        .map(|n| message(&format!("m{n}"), n, "text", false))
        .collect();
    let mut shuffled = ordered.clone();
    shuffled.swap(3, 31);
    shuffled.swap(7, 12);
    let mut duplicate = ordered.clone();
    duplicate.push(message("m5", 40, "again", false));
    let mut ties = ordered.clone();
    ties[10].ordinal = 9;
    for items in [ordered, shuffled, duplicate, ties, Vec::new()] {
        assert_eq!(ThreadView::from_snapshot(snapshot(items.clone())), placed(items));
    }
}

#[test]
fn a_failed_command_is_shown_until_one_succeeds() {
    let mut store = Store::default();
    store.apply(Update::Failed {
        request: "r".into(),
        command: None,
        error: RpcError::new(ftll_protocol::ErrorCode::Conflict, "busy"),
    });
    assert_eq!(store.last_error.as_deref(), Some("busy"));
    store.apply(Update::Replied {
        request: "r2".into(),
        reply: Reply::Accepted,
    });
    assert_eq!(store.last_error, None);
}

#[test]
fn a_new_log_drops_everything_from_the_old_one() {
    let mut store = Store::default();
    let connected = |log: &str| Update::Connected {
        machine: "m".into(),
        log: log.into(),
    };
    store.apply(connected("log_a"));
    let mut running = thread("t1");
    running.status = ThreadStatus::Running;
    shell(
        &mut store,
        StreamItem::Shell(ShellSnapshot {
            seq: Seq(4),
            projects: vec![project()],
            threads: vec![running.clone()],
            default_runtime_mode: Default::default(),
            agents: Vec::new(),
        }),
    );
    on_thread(
        &mut store,
        StreamItem::Thread(ThreadSnapshot {
            seq: Seq(4),
            thread: running,
            runs: vec![],
            items: vec![],
            log: None,
            queue: Vec::new(),
            usage: None,
            session_from: None,
            undelivered: Vec::new(),
        }),
    );

    store.apply(connected("log_a"));
    assert_eq!(
        store.shell.threads.len(),
        1,
        "a reconnect to the same log keeps it all"
    );

    store.apply(connected("log_b"));
    assert_eq!(store.shell, Shell::default());
    assert!(
        store.threads.is_empty(),
        "no stale running thread survives a wiped daemon"
    );
}

// Approvals
#[test]
fn waiting_on_the_user_and_runtime_modes_fold_into_the_shell_and_the_thread() {
    let mut store = Store::default();
    shell(
        &mut store,
        StreamItem::Shell(ShellSnapshot {
            seq: Seq(1),
            projects: vec![project()],
            threads: vec![thread("t1")],
            default_runtime_mode: RuntimeMode::ApprovalRequired,
            agents: Vec::new(),
        }),
    );
    on_thread(
        &mut store,
        StreamItem::Thread(ThreadSnapshot {
            seq: Seq(1),
            thread: thread("t1"),
            runs: vec![],
            items: vec![],
            log: None,
            queue: Default::default(),
            session_from: Default::default(),
            undelivered: Default::default(),
            usage: Default::default(),
        }),
    );
    let waiting = Event::ThreadStatusChanged {
        activity: None,
        thread: "t1".into(),
        status: ThreadStatus::NeedsApproval,
    };
    let mode = Event::ThreadRuntimeModeSet {
        thread: "t1".into(),
        mode: RuntimeMode::FullAccess,
    };
    let grant = |pattern: &str| ftll_protocol::PermissionGrant {
        action: "shell".into(),
        pattern: pattern.into(),
    };
    let granted = Event::ThreadPermissionsGranted {
        thread: "t1".into(),
        grants: vec![grant("git push *"), grant("cargo test *")],
    };
    let revoked = Event::ThreadPermissionRevoked {
        thread: "t1".into(),
        grant: grant("git push *"),
    };
    for (seq, event) in [(2, waiting), (3, mode), (4, granted), (5, revoked)] {
        shell(&mut store, record(seq, event.clone()));
        on_thread(&mut store, record(seq, event));
    }
    shell(
        &mut store,
        record(
            6,
            Event::DefaultRuntimeModeSet {
                mode: RuntimeMode::AutoAcceptEdits,
            },
        ),
    );

    let listed = store.shell.thread(&"t1".into()).unwrap();
    assert_eq!(
        (listed.status, listed.runtime_mode),
        (ThreadStatus::NeedsApproval, RuntimeMode::FullAccess)
    );
    assert_eq!(store.shell.default_runtime_mode, RuntimeMode::AutoAcceptEdits);
    let view = &store.threads[&ThreadId::from("t1")];
    assert!(
        view.running(),
        "a thread waiting on the user still has its run going"
    );
    assert_eq!(view.thread.runtime_mode, RuntimeMode::FullAccess);
    assert_eq!(view.thread.grants, [grant("cargo test *")]);
    assert_eq!(listed.grants, [grant("cargo test *")]);
}
