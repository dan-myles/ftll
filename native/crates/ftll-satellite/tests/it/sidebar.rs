//! Thread management and search through the protocol, on a scripted backend.

use std::time::Duration;

use ftll_protocol::{
    Command, Project, Reply, Request, SearchHit, StreamItem, Thread, ThreadId, TurnItemBody,
};
use ftll_testkit::{Client, Daemon};

pub(crate) async fn add_project(client: &mut Client, path: &std::path::Path) -> Project {
    match client
        .command(Command::ProjectAdd {
            path: path.to_str().unwrap().into(),
        })
        .await
    {
        Ok(Reply::Project { project }) => project,
        other => panic!("expected a project, got {other:?}"),
    }
}

pub(crate) async fn create_thread(client: &mut Client, project: &Project) -> Thread {
    match client
        .command(Command::ThreadCreate {
            project: project.id.clone(),
            title: None,
            model: None,
            workspace: Default::default(),
        })
        .await
    {
        Ok(Reply::Thread { thread }) => thread,
        other => panic!("expected a thread, got {other:?}"),
    }
}

pub(crate) async fn search(client: &mut Client, query: &str) -> Vec<SearchHit> {
    match client
        .command(Command::ThreadSearch {
            query: query.into(),
            limit: 20,
            channel: None,
        })
        .await
    {
        Ok(Reply::SearchResults { hits, .. }) => hits,
        other => panic!("expected search results, got {other:?}"),
    }
}

/// The thread as a new shell subscriber sees it.
pub(crate) async fn shell_thread(daemon: &Daemon, id: &ThreadId) -> Option<Thread> {
    let mut client = Client::connect(daemon.addr).await;
    client
        .request(Request::SubscribeShell { after: None })
        .await
        .unwrap();
    let snapshot = match client.next_item().await {
        StreamItem::Shell(snapshot) => snapshot,
        other => panic!("expected a shell snapshot, got {other:?}"),
    };
    snapshot.threads.into_iter().find(|t| &t.id == id)
}

/// Sends `text` and waits until the thread is idle again with its reply recorded.
pub(crate) async fn converse(client: &mut Client, daemon: &Daemon, thread: &ThreadId, text: &str) {
    client
        .command(Command::MessageSend {
            thread: thread.clone(),
            text: text.into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
        .unwrap();
    for _ in 0..200 {
        if shell_thread(daemon, thread)
            .await
            .is_some_and(|t| !t.status.is_running())
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the reply to {text:?} never finished");
}

pub(crate) async fn transcript(daemon: &Daemon, id: &ThreadId) -> ftll_protocol::ThreadSnapshot {
    let mut client = Client::connect(daemon.addr).await;
    client
        .request(Request::SubscribeThread {
            thread: id.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    match client.next_item().await {
        StreamItem::Thread(snapshot) => snapshot,
        other => panic!("expected a thread snapshot, got {other:?}"),
    }
}

/// The ids the user messages of `snapshot` were sent under.
pub(crate) fn user_ids(
    backend: &ftll_testkit::Scripted,
    snapshot: &ftll_protocol::ThreadSnapshot,
) -> Vec<String> {
    let prompts = backend.prompts.lock().unwrap();
    snapshot
        .items
        .iter()
        .filter(|i| matches!(i.body, TurnItemBody::UserMessage { .. }))
        .map(|i| prompts[i.run.as_ref().unwrap()].clone())
        .collect()
}

pub(crate) fn reply_saying(
    snapshot: &ftll_protocol::ThreadSnapshot,
    said: &str,
) -> ftll_protocol::TurnItemId {
    snapshot
        .items
        .iter()
        .find(|i| matches!(&i.body, TurnItemBody::AssistantMessage { text, .. } if text == said))
        .unwrap()
        .id
        .clone()
}

pub(crate) async fn fork(client: &mut Client, thread: &ThreadId, item: ftll_protocol::TurnItemId) -> Thread {
    match client
        .command(Command::ThreadFork {
            thread: thread.clone(),
            item: Some(item),
        })
        .await
    {
        Ok(Reply::Thread { thread }) => thread,
        other => panic!("expected the fork, got {other:?}"),
    }
}

fn renamed(title: &str) -> ftll_backend::BackendEventKind {
    ftll_backend::BackendEventKind::Renamed { title: title.into() }
}

async fn title_of(daemon: &Daemon, id: &ThreadId) -> String {
    shell_thread(daemon, id).await.unwrap().title
}

#[tokio::test]
async fn an_upgrade_keeps_a_named_threads_title_and_lets_an_unnamed_one_take_the_backends() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = data.path().join("ftlld.sqlite");
    {
        let mut store = ftll_satellite::store::Store::open(&path).unwrap();
        let project: Project = serde_json::from_value(serde_json::json!({
            "id": "p1", "name": "old", "path": folder.path().to_str().unwrap(), "created_at": 1
        }))
        .unwrap();
        let thread = |id: &str, title: &str| -> Thread {
            serde_json::from_value(serde_json::json!({
                "id": id, "project": "p1", "title": title, "backend": "scripted", "model": null,
                "status": "idle", "created_at": 1, "updated_at": 1
            }))
            .unwrap()
        };
        store
            .append(ftll_satellite::store::Batch {
                events: vec![
                    ftll_protocol::Event::ProjectAdded { project },
                    ftll_protocol::Event::ThreadCreated {
                        thread: thread("named", "Named by hand"),
                    },
                    ftll_protocol::Event::ThreadCreated {
                        thread: thread("unnamed", "New thread"),
                    },
                ],
                ..ftll_satellite::store::Batch::default()
            })
            .unwrap();
    }
    // Back to legacy schema 3: before title ownership, search, recorded message ids and subjects.
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(
        "DROP TABLE search; DROP TABLE search_docs; DROP TABLE search_titles; DROP TABLE message_refs; DROP TABLE git_checkpoints; DROP TABLE git_pr_marks; DROP TABLE git_pr_wakes; DROP TABLE clone_jobs; DROP TABLE git_restores; DROP TABLE push_hook_approvals;
         DROP TABLE schema_versions; DROP TABLE thread_composer; DROP TABLE thread_slots;
         DROP TRIGGER item_blobs; DROP TABLE queue_attachments; DROP TABLE queue; DROP TABLE usage; DROP TABLE usage_by_run;
         DROP TABLE outbox; DROP TABLE session_starts; DROP TABLE attachment_blobs;
         ALTER TABLE sessions DROP COLUMN mark;
         UPDATE threads SET json = json_remove(json, '$.sidebar');
         INSERT INTO sessions (thread, backend, session) VALUES ('named', 'scripted', 'ses_named');
         INSERT INTO sessions (thread, backend, session) VALUES ('unnamed', 'scripted', 'ses_unnamed');
         PRAGMA user_version = 3;",
    )
    .unwrap();
    drop(conn);

    let daemon = Daemon::start(data.path()).await;
    for session in ["ses_named", "ses_unnamed"] {
        daemon.backend.emit_any(
            &ftll_backend::SessionId(session.into()),
            renamed("From the backend"),
        );
    }
    tokio::time::timeout(Duration::from_secs(60), async {
        while title_of(&daemon, &"unnamed".into()).await != "From the backend" {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the backend's rename reached the upgraded thread");
    assert_eq!(
        title_of(&daemon, &"named".into()).await,
        "Named by hand",
        "a name is never overwritten"
    );
    assert_eq!(title_of(&daemon, &"unnamed".into()).await, "From the backend");
}
