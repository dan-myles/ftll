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
    }
}

fn thread() -> Thread {
    Thread {
        id: "t1".into(),
        project: "p1".into(),
        title: "New thread".into(),
        backend: "opencode".into(),
        model: None,
        status: ThreadStatus::Idle,
        created_at: 1,
        updated_at: 1,
        sidebar: Default::default(),
        workspace: None,
    }
}

fn reply_streaming() -> Vec<Event> {
    let run = Run {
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
