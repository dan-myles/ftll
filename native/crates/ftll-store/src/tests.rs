use ftll_protocol::{
    ErrorCode, ItemStatus, Project, Run, RunOutcome, RunStatus, Thread, ThreadStatus, TurnItem, TurnItemBody,
};

use super::*;

fn project() -> Project {
    Project {
        id: "p1".into(),
        name: "app".into(),
        path: "/src/app".into(),
        created_at: 1,
        sidebar: Default::default(),
        checkouts: Vec::new(),
        trust: Default::default(),
        git: None,
        remote: None,
        repo: None,
    }
}

fn thread() -> Thread {
    Thread {
        group: None,
        id: "t1".into(),
        project: "p1".into(),
        title: "New thread".into(),
        backend: "opencode".into(),
        model: None,
        variant: None,
        status: ThreadStatus::Idle,
        created_at: 1,
        updated_at: 1,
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

fn reply_streaming() -> Vec<Event> {
    let run = Run {
        login: None,
        id: "run1".into(),
        thread: "t1".into(),
        status: RunStatus::Running,
        started_at: 2,
        ended_at: None,
    };
    let item = TurnItem {
        id: "i1".into(),
        thread: "t1".into(),
        run: Some("run1".into()),
        ordinal: 0,
        status: ItemStatus::Running,
        body: TurnItemBody::AssistantMessage {
            text: "po".into(),
            streaming: true,
        },
        parent: None,
        started_at: None,
        ended_at: None,
    };
    vec![
        Event::RunStarted { run },
        Event::ItemUpserted { item },
        Event::ItemTextAppended {
            thread: "t1".into(),
            item: "i1".into(),
            text: "ng".into(),
        },
    ]
}

/// A subject of a role's own, with rows that refer to the log's, as the satellite's do.
const SIDE: Subject = Subject {
    name: "side",
    steps: &["CREATE TABLE side (thread TEXT PRIMARY KEY REFERENCES threads (id), note TEXT NOT NULL);"],
    legacy: &[],
};

#[test]
fn events_update_the_projections_and_fold_streamed_text() {
    let mut store = Store::open_in_memory(&[]).unwrap();
    store
        .append_events(vec![
            Event::ProjectAdded { project: project() },
            Event::ThreadCreated { thread: thread() },
        ])
        .unwrap();
    let records = store.append_events(reply_streaming()).unwrap();
    assert_eq!(records.iter().map(|r| r.seq.0).collect::<Vec<_>>(), [3, 4, 5]);

    let shell = store.shell_snapshot().unwrap();
    assert_eq!(shell.projects, [project()]);
    assert_eq!(shell.threads[0].status, ThreadStatus::Running);
    let snapshot = store.thread_snapshot(&"t1".into()).unwrap().unwrap();
    assert_eq!(snapshot.seq, Seq(5));
    assert_eq!(
        snapshot.items[0].body,
        TurnItemBody::AssistantMessage {
            text: "pong".into(),
            streaming: true
        }
    );

    store
        .append_events(vec![Event::RunFinished {
            thread: "t1".into(),
            run: "run1".into(),
            outcome: RunOutcome::Completed,
        }])
        .unwrap();
    let snapshot = store.thread_snapshot(&"t1".into()).unwrap().unwrap();
    assert_eq!(snapshot.runs[0].status, RunStatus::Completed);
    assert_eq!(snapshot.thread.status, ThreadStatus::Idle);
    assert_eq!(
        store
            .events_after(Seq(0), None)
            .unwrap()
            .iter()
            .map(|r| r.seq.0)
            .collect::<Vec<_>>(),
        [1, 2, 3, 6],
        "transcript detail stays out of the shell stream"
    );
}

#[test]
fn a_subjects_rows_commit_with_the_events_or_not_at_all() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("log.sqlite");
    let mut store = Store::open(&path, &[&SIDE]).unwrap();
    let mut append = store.begin().unwrap();
    append.event(Event::ProjectAdded { project: project() }).unwrap();
    append.event(Event::ThreadCreated { thread: thread() }).unwrap();
    append
        .tx()
        .execute("INSERT INTO side (thread, note) VALUES ('t1', 'kept')", [])
        .unwrap();
    append
        .receipt(&"r1".into(), Reply::Thread { thread: thread() })
        .unwrap();
    let records = append.commit().unwrap();
    assert_eq!(records.len(), 2);

    // Dropped without a commit: neither the event nor the subject's row lands.
    let mut append = store.begin().unwrap();
    append
        .event(Event::ThreadRenamed {
            thread: "t1".into(),
            title: "lost".into(),
        })
        .unwrap();
    append.tx().execute("UPDATE side SET note = 'lost'", []).unwrap();
    drop(append);

    let log = store.log().clone();
    drop(store);
    let store = Store::open(&path, &[&SIDE]).unwrap();
    assert_eq!(store.log(), &log, "the log keeps its id across opens");
    assert_eq!(store.last_seq().unwrap(), Seq(2));
    assert_eq!(store.thread(&"t1".into()).unwrap().unwrap().title, "New thread");
    let note: String = store
        .conn()
        .query_row("SELECT note FROM side", [], |row| row.get(0))
        .unwrap();
    assert_eq!(note, "kept");
    assert_eq!(
        store.receipt(&"r1".into()).unwrap(),
        Some(Ok(Reply::Thread { thread: thread() }))
    );
}

#[test]
fn a_failed_event_writes_nothing() {
    let mut store = Store::open_in_memory(&[]).unwrap();
    store
        .append_events(vec![Event::ProjectAdded { project: project() }])
        .unwrap();
    let duplicate = store.append_events(vec![
        Event::ThreadCreated { thread: thread() },
        Event::ProjectAdded { project: project() },
    ]);
    assert!(duplicate.is_err());
    assert_eq!(store.last_seq().unwrap(), Seq(1));
    assert_eq!(store.threads().unwrap(), []);
}

#[test]
fn deleting_a_thread_clears_its_projections_but_keeps_its_events() {
    let mut store = Store::open_in_memory(&[]).unwrap();
    store
        .append_events(vec![
            Event::ProjectAdded { project: project() },
            Event::ThreadCreated { thread: thread() },
        ])
        .unwrap();
    store.append_events(reply_streaming()).unwrap();
    store
        .append_events(vec![Event::ThreadDeleted { thread: "t1".into() }])
        .unwrap();
    assert_eq!(store.thread_snapshot(&"t1".into()).unwrap(), None);
    for table in ["items", "runs", "item_text", "search_titles"] {
        let rows: i64 = store
            .conn()
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 0, "{table}");
    }
    assert_eq!(store.events_after(Seq(0), Some(&"t1".into())).unwrap().len(), 5);
}

#[test]
fn error_outcomes_are_remembered_and_the_first_one_stays() {
    let mut store = Store::open_in_memory(&[]).unwrap();
    let refused = Err(RpcError::new(ErrorCode::Conflict, "busy"));
    store.save_receipt(&"r-err".into(), &refused).unwrap();
    store.save_receipt(&"r-err".into(), &Ok(Reply::Accepted)).unwrap();
    assert_eq!(store.receipt(&"r-err".into()).unwrap(), Some(refused));
}

// Commander
#[test]
fn a_mirror_holds_the_same_log_and_serves_the_same_snapshots() {
    let mut origin = Store::open_in_memory(&[]).unwrap();
    origin
        .append_events(vec![
            Event::ProjectAdded { project: project() },
            Event::ThreadCreated { thread: thread() },
        ])
        .unwrap();
    origin.append_events(reply_streaming()).unwrap();

    let mut mirror = Store::open_mirror_in_memory(origin.log()).unwrap();
    assert_eq!(mirror.log(), origin.log());
    // In two pages, as a replication feed sends them.
    let mut after = Seq(0);
    loop {
        let page = origin.log_after(after, 2).unwrap();
        let Some(last) = page.last() else { break };
        after = last.seq;
        let mut append = mirror.begin().unwrap();
        for record in page {
            append.mirror(record).unwrap();
        }
        append.commit().unwrap();
    }
    assert_eq!(
        mirror.log_after(Seq(0), 100).unwrap(),
        origin.log_after(Seq(0), 100).unwrap()
    );
    assert_eq!(mirror.last_seq().unwrap(), origin.last_seq().unwrap());
    let snapshot = mirror.thread_snapshot(&"t1".into()).unwrap().unwrap();
    assert_eq!(snapshot, origin.thread_snapshot(&"t1".into()).unwrap().unwrap());
    assert_eq!(snapshot.log.as_ref(), Some(origin.log()));
    assert_eq!(mirror.shell_snapshot().unwrap(), origin.shell_snapshot().unwrap());
}

#[test]
fn streaming_reuses_write_statements_on_the_origin_and_mirror() {
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let mut origin = Store::open_in_memory(&[]).unwrap();
    let mut mirror = Store::open_mirror_in_memory(origin.log()).unwrap();
    let mut events = vec![
        Event::ProjectAdded { project: project() },
        Event::ThreadCreated { thread: thread() },
    ];
    let reply = reply_streaming();
    events.extend_from_slice(&reply);
    let initial = origin.append_events(events).unwrap();
    let mut append = mirror.begin().unwrap();
    for record in initial {
        append.mirror(record).unwrap();
    }
    append.commit().unwrap();

    // SQLite calls the authorizer when compiling a statement, even when it writes no rows.
    let prepares = Arc::new(AtomicUsize::new(0));
    for store in [&origin, &mirror] {
        store.conn().flush_prepared_statement_cache();
        let count = prepares.clone();
        store.conn().authorizer(Some(move |ctx: AuthContext<'_>| {
            if matches!(
                ctx.action,
                AuthAction::Insert {
                    table_name: "events" | "items" | "item_text"
                } | AuthAction::Delete {
                    table_name: "item_text"
                }
            ) {
                count.fetch_add(1, Ordering::Relaxed);
            }
            Authorization::Allow
        }));
    }
    // Replacing the body clears the previous delta. Each pair commits separately.
    let mut updates = reply[1..].to_vec();
    for n in 0..32 {
        let Event::ItemTextAppended { text, .. } = &mut updates[1] else {
            unreachable!()
        };
        *text = n.to_string();
        let mut append = mirror.begin().unwrap();
        for record in origin.append_events(updates.clone()).unwrap() {
            append.mirror(record).unwrap();
        }
        append.commit().unwrap();
    }
    assert_eq!(
        prepares.load(Ordering::Relaxed),
        8,
        "four statements per connection"
    );
    for store in [&origin, &mirror] {
        let item = store.item(&"i1".into()).unwrap().unwrap();
        assert!(matches!(item.body, TurnItemBody::AssistantMessage { text, .. } if text == "po31"));
    }
}

#[test]
fn a_mirror_refuses_an_event_it_already_has_or_another_log() {
    let mut origin = Store::open_in_memory(&[]).unwrap();
    origin
        .append_events(vec![Event::ProjectAdded { project: project() }])
        .unwrap();
    let record = origin.log_after(Seq(0), 1).unwrap().remove(0);
    let mut mirror = Store::open_mirror_in_memory(origin.log()).unwrap();
    let mut append = mirror.begin().unwrap();
    append.mirror(record.clone()).unwrap();
    append.commit().unwrap();
    let mut append = mirror.begin().unwrap();
    assert!(append.mirror(record).is_err());
    drop(append);

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mirror.sqlite");
    drop(Store::open_mirror(&path, &"log_a".into()).unwrap());
    assert!(Store::open_mirror(&path, &"log_a".into()).is_ok());
    assert!(Store::open_mirror(&path, &"log_b".into()).is_err());
}

#[test]
fn a_relayed_event_takes_this_logs_next_seq_and_changes_no_projection() {
    let mut store = Store::open_in_memory(&[]).unwrap();
    let mut append = store.begin().unwrap();
    append
        .relay(Event::ProjectAdded { project: project() }, 42)
        .unwrap();
    let records = append.commit().unwrap();
    assert_eq!((records[0].seq, records[0].at), (Seq(1), 42));
    assert!(store.projects().unwrap().is_empty());
    assert_eq!(store.events_after(Seq(0), None).unwrap(), records);
}

/// Composer: every role that folds the log (the satellite, a commander's mirror) serves a thread's
/// queue, usage and undelivered messages in its snapshot, the same as the app folds them.
#[test]
fn a_snapshot_carries_the_composer_state_its_events_left() {
    let mut store = Store::open_in_memory(&[]).unwrap();
    let queued = |id: &str| ftll_protocol::QueuedMessage {
        login: None,
        waiting_for_slot: false,
        command: None,
        id: id.into(),
        text: format!("text {id}"),
        attachments: Vec::new(),
        error: None,
        returned: false,
        item: None,
        maybe_received: false,
    };
    let user = TurnItem {
        id: "u1".into(),
        thread: "t1".into(),
        run: None,
        ordinal: 0,
        status: ItemStatus::Completed,
        body: TurnItemBody::UserMessage {
            text: "hi".into(),
            attachments: Vec::new(),
        },
        parent: None,
        started_at: None,
        ended_at: None,
    };
    store
        .append_events(vec![
            Event::ProjectAdded { project: project() },
            Event::ThreadCreated { thread: thread() },
            Event::ItemUpserted { item: user },
            Event::QueueAdded {
                thread: "t1".into(),
                message: queued("q1"),
            },
            Event::QueueAdded {
                thread: "t1".into(),
                message: queued("q2"),
            },
            Event::QueueMoved {
                thread: "t1".into(),
                id: "q2".into(),
                to: 0,
            },
            Event::ThreadUsage {
                thread: "t1".into(),
                usage: ftll_protocol::Usage {
                    context_tokens: 42,
                    context_window: Some(100),
                },
            },
            Event::DeliveryFailed {
                thread: "t1".into(),
                item: "u1".into(),
                error: "connection reset".into(),
                refused: false,
            },
        ])
        .unwrap();
    let snapshot = store.thread_snapshot(&"t1".into()).unwrap().unwrap();
    let order: Vec<&str> = snapshot.queue.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(order, ["q2", "q1"]);
    assert_eq!(snapshot.usage.map(|u| u.context_tokens), Some(42));
    assert_eq!(snapshot.undelivered.len(), 1);

    // A rewind past the message drops what it said about it.
    store
        .append_events(vec![Event::ItemsRemoved {
            thread: "t1".into(),
            ordinal: 0,
        }])
        .unwrap();
    let snapshot = store.thread_snapshot(&"t1".into()).unwrap().unwrap();
    assert!(snapshot.undelivered.is_empty() && snapshot.items.is_empty());
    assert_eq!(snapshot.queue.len(), 2);
}

#[test]
fn cumulative_usage_is_counted_once_under_the_model_at_run_start() {
    let mut store = Store::open_in_memory(&[]).unwrap();
    let mut thread = thread();
    thread.model = Some("test/first".into());
    store
        .append_events(vec![
            Event::ProjectAdded { project: project() },
            Event::ThreadCreated { thread },
        ])
        .unwrap();
    let mut events = reply_streaming();
    let Event::ItemUpserted { mut item } = events[1].clone() else {
        unreachable!()
    };
    item.id = "usage".into();
    item.ordinal = 1;
    for input in [4, 9] {
        item.body = TurnItemBody::Usage {
            usage: ftll_protocol::TokenUsage {
                input,
                ..Default::default()
            },
        };
        events.push(Event::ItemUpserted { item: item.clone() });
    }
    events.push(Event::RunFinished {
        thread: "t1".into(),
        run: "run1".into(),
        outcome: RunOutcome::Completed,
    });
    events.push(Event::ThreadConfigured {
        thread: "t1".into(),
        model: Some("test/next".into()),
        variant: None,
    });
    let mut append = store.begin().unwrap();
    append.at = 2;
    for event in events {
        if matches!(event, Event::RunFinished { .. }) {
            append.at = 86_400_000; // Midnight on the next UTC day.
        }
        append.event(event).unwrap();
    }
    append.commit().unwrap();
    let recorded = |store: &Store| {
        let ended: i64 = store
            .conn()
            .query_row("SELECT ended FROM usage_by_run WHERE run='run1'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(ended, 86_400_000);
        store
            .conn()
            .query_row(
                "SELECT model, sum(json_extract(usage, '$.input'))
             FROM usage_by_run WHERE ended IS NOT NULL",
                [],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
            )
            .unwrap()
    };
    assert_eq!(recorded(&store), ("test/first".into(), 9));
    store.conn().execute_batch("DROP TABLE usage_by_run").unwrap();
    store
        .conn()
        .execute_batch(crate::migrations::LOG.steps[5])
        .unwrap();
    assert_eq!(recorded(&store), ("test/first".into(), 9));
}

#[test]
fn old_projects_default_to_mint_and_recover_the_most_recent_archive_transition() {
    use ftll_protocol::sidebar::ProjectColor;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.db");
    {
        let store = Store::open(&path, &[]).unwrap();
        let conn = store.conn();
        let mut old = serde_json::to_value(project()).unwrap();
        old["sidebar"].as_object_mut().unwrap().remove("color");
        let added = serde_json::json!({"event":"project.added","project":old});
        conn.execute(
            "INSERT INTO events (at, shell, json) VALUES (1, 1, ?1)",
            [added.to_string()],
        )
        .unwrap();
        for (at, archived) in [(10, true), (20, false), (30, true), (40, true)] {
            old["sidebar"]["archived"] = archived.into();
            old["sidebar"]["pinned"] = (at == 40).into();
            let change = serde_json::json!({"event":"project.updated","project":old});
            conn.execute(
                "INSERT INTO events (at, shell, json) VALUES (?1, 1, ?2)",
                params![at, change.to_string()],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO projects (id, path, json) VALUES ('p1', '/src/app', ?1)",
            [old.to_string()],
        )
        .unwrap();
        conn.execute("UPDATE schema_versions SET version=6 WHERE subject='log'", [])
            .unwrap();
    }
    let store = Store::open(&path, &[]).unwrap();
    let sidebar = store.project(&"p1".into()).unwrap().unwrap().sidebar;
    assert_eq!(sidebar.color, ProjectColor::Mint);
    assert_eq!(sidebar.archived_at, Some(30));
    assert!(sidebar.pinned && sidebar.archived);
    let mut mirror = Store::open_mirror_in_memory(&"old".into()).unwrap();
    let mut batch = mirror.begin().unwrap();
    for record in store.events_after(Seq(0), None).unwrap() {
        batch.mirror(record).unwrap();
    }
    batch.commit().unwrap();
    assert_eq!(mirror.project(&"p1".into()).unwrap().unwrap().sidebar, sidebar);
}
