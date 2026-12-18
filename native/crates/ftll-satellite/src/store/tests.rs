use ftll_protocol::{ItemStatus, TurnItem, TurnItemBody};

use super::*;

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
