use ftll_protocol::{
    ItemStatus, Project, Run, RunOutcome, RunStatus, Seq, Thread, ThreadStatus, TurnItem, TurnItemBody,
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

fn seeded(store: &mut Store) {
    store
        .append(Batch {
            events: vec![
                Event::ProjectAdded { project: project() },
                Event::ThreadCreated { thread: thread() },
            ],
            session: Some(("t1".into(), "opencode".into(), SessionId("ses_1".into()))),
            receipt: Some(("r1".into(), Reply::Thread { thread: thread() })),
            ..Batch::default()
        })
        .unwrap();
}

fn start_run_with_reply(store: &mut Store) {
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
    store
        .append(Batch {
            events: vec![
                Event::RunStarted { run },
                Event::ItemUpserted { item },
                Event::ItemTextAppended {
                    thread: "t1".into(),
                    item: "i1".into(),
                    text: "ng".into(),
                },
            ],
            ..Batch::default()
        })
        .unwrap();
}

#[test]
fn projections_follow_the_log() {
    let mut store = Store::open_in_memory().unwrap();
    seeded(&mut store);
    start_run_with_reply(&mut store);

    let shell = store.shell_snapshot().unwrap();
    assert_eq!(shell.projects, [project()]);
    assert_eq!(shell.threads[0].status, ThreadStatus::Running);

    let snapshot = store.thread_snapshot(&"t1".into()).unwrap().unwrap();
    assert_eq!(snapshot.seq, Seq(6));
    assert_eq!(
        snapshot.items[0].body,
        TurnItemBody::AssistantMessage {
            text: "pong".into(),
            streaming: true
        }
    );

    store
        .append(Batch {
            events: vec![Event::RunFinished {
                thread: "t1".into(),
                run: "run1".into(),
                outcome: RunOutcome::Completed,
            }],
            ..Batch::default()
        })
        .unwrap();
    let snapshot = store.thread_snapshot(&"t1".into()).unwrap().unwrap();
    assert_eq!(snapshot.runs[0].status, RunStatus::Completed);
    assert_eq!(snapshot.thread.status, ThreadStatus::Idle);
}

#[test]
fn shell_and_thread_replays_filter_the_log() {
    let mut store = Store::open_in_memory().unwrap();
    seeded(&mut store);
    start_run_with_reply(&mut store);

    let shell: Vec<u64> = store
        .events_after(Seq(0), None)
        .unwrap()
        .iter()
        .map(|r| r.seq.0)
        .collect();
    assert_eq!(
        shell,
        [1, 2, 4],
        "the session binding and transcript detail stay out of the shell stream"
    );
    let thread: Vec<u64> = store
        .events_after(Seq(2), Some(&"t1".into()))
        .unwrap()
        .iter()
        .map(|r| r.seq.0)
        .collect();
    assert_eq!(thread, [3, 4, 5, 6]);
}

#[test]
fn receipts_sessions_and_the_log_id_survive_a_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ftlld.sqlite");
    let log = {
        let mut store = Store::open(&path).unwrap();
        seeded(&mut store);
        store.log().clone()
    };
    let store = Store::open(&path).unwrap();
    assert_eq!(store.log(), &log);
    assert_eq!(
        store.receipt(&"r1".into()).unwrap(),
        Some(Ok(Reply::Thread { thread: thread() }))
    );
    assert_eq!(
        store.session(&"t1".into()).unwrap(),
        Some(SessionId("ses_1".into()))
    );
    assert_eq!(store.last_seq().unwrap(), Seq(3));
}

#[test]
fn a_failed_batch_writes_nothing() {
    let mut store = Store::open_in_memory().unwrap();
    seeded(&mut store);
    let duplicate = store.append(Batch {
        events: vec![Event::ProjectAdded { project: project() }],
        ..Batch::default()
    });
    assert!(duplicate.is_err());
    assert_eq!(store.last_seq().unwrap(), Seq(3));
}

#[test]
fn streamed_text_folds_into_reads_until_the_item_is_upserted_whole() {
    let mut store = Store::open_in_memory().unwrap();
    seeded(&mut store);
    start_run_with_reply(&mut store);
    let appended: i64 = store
        .conn()
        .query_row("SELECT COUNT(*) FROM item_text", [], |row| row.get(0))
        .unwrap();
    assert_eq!(appended, 1, "an append is one row, not a rewrite of the item");
    let running = store.running_items(&"run1".into()).unwrap();
    assert_eq!(
        running[0].body,
        TurnItemBody::AssistantMessage {
            text: "pong".into(),
            streaming: true
        }
    );

    let mut done = running[0].clone();
    done.status = ItemStatus::Completed;
    done.body = TurnItemBody::AssistantMessage {
        text: "pong".into(),
        streaming: false,
    };
    store
        .append(Batch {
            events: vec![Event::ItemUpserted { item: done.clone() }],
            ..Batch::default()
        })
        .unwrap();
    assert_eq!(
        store.item(&"i1".into()).unwrap(),
        Some(done),
        "the whole body replaced the appends"
    );
}

#[test]
fn error_outcomes_are_remembered_and_schema_1_replies_still_read() {
    let mut store = Store::open_in_memory().unwrap();
    let refused = Err(ftll_protocol::RpcError::new(
        ftll_protocol::ErrorCode::Conflict,
        "busy",
    ));
    store.save_receipt(&"r-err".into(), &refused).unwrap();
    store.save_receipt(&"r-err".into(), &Ok(Reply::Accepted)).unwrap();
    assert_eq!(
        store.receipt(&"r-err".into()).unwrap(),
        Some(refused),
        "the first outcome stays"
    );

    store
        .conn()
        .execute(
            "INSERT INTO receipts (request, reply) VALUES ('r-old', ?1)",
            [serde_json::to_string(&Reply::Accepted).unwrap()],
        )
        .unwrap();
    assert_eq!(store.receipt(&"r-old".into()).unwrap(), Some(Ok(Reply::Accepted)));
}

#[test]
fn an_item_is_found_again_by_its_backend_key_after_a_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ftlld.sqlite");
    {
        let mut store = Store::open(&path).unwrap();
        seeded(&mut store);
        start_run_with_reply(&mut store);
        store
            .append(Batch {
                keys: vec![("t1".into(), "text:msg_a:0".into(), "i1".into())],
                ..Batch::default()
            })
            .unwrap();
    }
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.slot(&"t1".into(), "text:msg_a:0").unwrap(),
        Some(Slot {
            id: "i1".into(),
            run: Some("run1".into()),
            ordinal: 0,
            open: true,
            started_at: None,
            ended_at: None,
            parent: None,
        })
    );
    assert_eq!(store.last_run(&"t1".into()).unwrap(), Some("run1".into()));
}

#[test]
fn upgrading_a_database_indexes_what_it_already_holds() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ftlld.sqlite");
    let mut store = Store::open(&path).unwrap();
    let project: ftll_protocol::Project = serde_json::from_value(serde_json::json!({
        "id": "p1", "name": "app", "path": "/src/app", "created_at": 1
    }))
    .unwrap();
    let thread: ftll_protocol::Thread = serde_json::from_value(serde_json::json!({
        "id": "t1", "project": "p1", "title": "Old work", "backend": "opencode",
        "model": null, "status": "idle", "created_at": 1, "updated_at": 1
    }))
    .unwrap();
    let reply = TurnItem {
        id: "i1".into(),
        thread: "t1".into(),
        run: None,
        ordinal: 0,
        status: ItemStatus::Completed,
        body: TurnItemBody::AssistantMessage {
            text: "The wombat digs".into(),
            streaming: false,
        },
        parent: None,
        started_at: None,
        ended_at: None,
    };
    store
        .append(Batch {
            events: vec![
                ftll_protocol::Event::ProjectAdded { project },
                ftll_protocol::Event::ThreadCreated { thread },
                ftll_protocol::Event::ItemUpserted { item: reply },
            ],
            ..Batch::default()
        })
        .unwrap();
    drop(store);
    // Back to legacy schema 3, as a database from before search (and before subjects) was.
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(
        "DROP TABLE search; DROP TABLE search_docs; DROP TABLE search_titles; DROP TABLE message_refs; DROP TABLE git_checkpoints; DROP TABLE git_pr_marks; DROP TABLE git_pr_wakes; DROP TABLE clone_jobs; DROP TABLE git_restores; DROP TABLE push_hook_approvals;
         DROP TABLE schema_versions; DROP TABLE thread_composer; DROP TABLE thread_slots;
         DROP TRIGGER item_blobs; DROP TABLE queue_attachments; DROP TABLE queue; DROP TABLE usage; DROP TABLE usage_by_run;
         DROP TABLE outbox; DROP TABLE session_starts; DROP TABLE attachment_blobs;
         ALTER TABLE sessions DROP COLUMN mark;
         UPDATE threads SET json = json_remove(json, '$.sidebar'); PRAGMA user_version = 3;",
    )
    .unwrap();
    drop(conn);

    let store = Store::open(&path).unwrap();
    let hits = store.search("wombat", 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].title, "Old work");
    assert_eq!(store.search("old", 10).unwrap()[0].snippet, None);
    let thread = store.thread(&"t1".into()).unwrap().unwrap();
    assert!(
        thread.sidebar.can.generate_title,
        "OpenCode threads keep OpenCode's titles"
    );
    assert!(
        !thread.sidebar.can.fork && thread.sidebar.can.predates_forks,
        "but their messages' ids were never recorded, so they don't offer forks"
    );
    assert_eq!(
        thread.sidebar.title_source,
        ftll_protocol::TitleSource::User,
        "a thread with a name keeps it"
    );
}
