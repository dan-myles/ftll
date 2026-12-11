//! Projects, threads and runs through the protocol, on a scripted backend.

use ftll_protocol::composer::Delivery;
use ftll_protocol::{
    Command, ErrorCode, Event, ItemStatus, Project, Reply, Request, RunOutcome, RunStatus, Seq, StreamItem,
    Thread, ThreadStatus, TurnItemBody,
};
use ftll_testkit::{Client, Daemon};

async fn add_project(client: &mut Client, path: &std::path::Path) -> Project {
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

async fn create_thread(client: &mut Client, project: &Project) -> Thread {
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

/// The next event on a thread subscription. Its workspace's git status rides the same
/// subscription, whenever it is read, so it is passed over.
async fn next_event(client: &mut Client) -> Event {
    loop {
        match client.next_item().await {
            StreamItem::Event(record) => return record.event,
            StreamItem::Git(_) => continue,
            other => panic!("expected an event, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn adding_a_folder_twice_gives_one_project_and_relative_paths_are_refused() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;

    let first = add_project(&mut client, folder.path()).await;
    let again = add_project(&mut client, folder.path()).await;
    assert_eq!(first, again);
    assert_eq!(
        client.command(Command::ProjectList).await,
        Ok(Reply::Projects {
            projects: vec![first]
        })
    );

    let relative = client.command(Command::ProjectAdd { path: "src".into() }).await;
    assert_eq!(relative.unwrap_err().code, ErrorCode::BadRequest);
}

#[tokio::test]
async fn a_message_streams_into_the_thread_and_a_retry_does_not_send_twice() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;

    let subscribed = client
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
            log: None,
        })
        .await;
    assert_eq!(subscribed, Ok(Reply::Subscribed));
    match client.next_item().await {
        StreamItem::Thread(snapshot) => assert!(snapshot.items.is_empty()),
        other => panic!("expected a snapshot, got {other:?}"),
    }

    let id = client.id();
    let send = Request::Command(Command::MessageSend {
        thread: thread.id.clone(),
        text: "Reply with exactly: pong".into(),
        attachments: Vec::new(),
        delivery: Delivery::Queue,
    });
    let first = client.request_as(id.clone(), send.clone()).await.unwrap();
    let retry = client.request_as(id, send).await.unwrap();
    assert_eq!(first, retry, "a repeated request id gets the first reply");
    assert_eq!(
        daemon.backend.sent.lock().unwrap().len(),
        1,
        "the retry didn't reach the backend"
    );

    let mut kinds = Vec::new();
    let mut streamed = String::new();
    loop {
        let event = next_event(&mut client).await;
        match &event {
            Event::ItemTextAppended { text, .. } => streamed.push_str(text),
            Event::RunFinished { outcome, .. } => {
                assert_eq!(outcome, &RunOutcome::Completed);
                kinds.push("run.finished");
                break;
            }
            Event::RunStarted { .. } => kinds.push("run.started"),
            Event::ItemUpserted { item } => kinds.push(match &item.body {
                TurnItemBody::UserMessage { .. } => "user",
                TurnItemBody::AssistantMessage { streaming: true, .. } => "assistant.streaming",
                TurnItemBody::AssistantMessage { .. } => "assistant.done",
                _ => "other",
            }),
            _ => {}
        }
    }
    assert_eq!(streamed, "pong");
    assert_eq!(
        kinds,
        [
            "run.started",
            "user",
            "assistant.streaming",
            "assistant.done",
            "run.finished"
        ]
    );
}

#[tokio::test]
async fn a_message_sent_while_running_waits_and_an_interrupt_leaves_it_queued() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    let send = |text: &str| Command::MessageSend {
        thread: thread.id.clone(),
        text: text.into(),
        attachments: Vec::new(),
        delivery: Delivery::Queue,
    };

    let Ok(Reply::MessageSent { run, .. }) = client.command(send("hang")).await else {
        panic!("message.send returns its run")
    };
    let busy = client.command(send("again")).await.unwrap();
    assert!(matches!(busy, Reply::MessageQueued { .. }), "got {busy:?}");

    client
        .command(Command::RunInterrupt {
            thread: thread.id.clone(),
            run,
        })
        .await
        .unwrap();
    // The interrupt lands through the backend's event stream; the thread frees up after it.
    for _ in 0..50 {
        if let Ok(Reply::MessageSent { .. }) = client.command(send("after")).await {
            assert_eq!(
                daemon.backend.sent.lock().unwrap()[..2],
                ["hang", "after"],
                "Stop left the queued message waiting instead of sending it"
            );
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("the thread never started a run after the interrupt");
}

#[tokio::test]
async fn the_shell_resumes_from_a_cursor_with_only_what_it_missed() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let first_folder = tempfile::tempdir().unwrap();
    let second_folder = tempfile::tempdir().unwrap();

    let mut client = Client::connect(daemon.addr).await;
    add_project(&mut client, first_folder.path()).await;
    client
        .request(Request::SubscribeShell { after: None })
        .await
        .unwrap();
    let cursor = match client.next_item().await {
        StreamItem::Shell(snapshot) => {
            assert_eq!(snapshot.projects.len(), 1);
            snapshot.seq
        }
        other => panic!("expected a snapshot, got {other:?}"),
    };
    drop(client);

    let mut other = Client::connect(daemon.addr).await;
    let second = add_project(&mut other, second_folder.path()).await;

    let mut client = Client::connect(daemon.addr).await;
    client
        .request(Request::SubscribeShell { after: Some(cursor) })
        .await
        .unwrap();
    match client.next_item().await {
        StreamItem::Event(record) => {
            assert!(record.seq > cursor);
            assert_eq!(record.event, Event::ProjectAdded { project: second });
        }
        other => panic!("expected only the missed event, got {other:?}"),
    }

    let mut stranger = Client::connect(daemon.addr).await;
    stranger
        .request(Request::SubscribeShell {
            after: Some(Seq(9_999)),
        })
        .await
        .unwrap();
    assert!(
        matches!(stranger.next_item().await, StreamItem::Shell(_)),
        "a cursor this log never reached gets a snapshot"
    );
}

#[tokio::test]
async fn a_restart_keeps_the_thread_and_ends_the_run_it_interrupted() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    client
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "hang".into(),
            attachments: Vec::new(),
            delivery: Delivery::Queue,
        })
        .await
        .unwrap();
    // Let the backend's started reply land.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    drop(client);
    daemon.stop();

    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    client
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    let snapshot = match client.next_item().await {
        StreamItem::Thread(snapshot) => snapshot,
        other => panic!("expected a snapshot, got {other:?}"),
    };
    assert_eq!(
        snapshot.thread.status,
        ThreadStatus::Interrupted,
        "the thread can be resumed"
    );
    assert_eq!(snapshot.runs[0].status, RunStatus::Interrupted);
    let bodies: Vec<_> = snapshot
        .items
        .iter()
        .map(|i| (i.status, i.body.clone()))
        .collect();
    assert_eq!(
        bodies,
        [
            (
                ItemStatus::Completed,
                TurnItemBody::UserMessage {
                    text: "hang".into(),
                    attachments: Vec::new()
                }
            ),
            (
                ItemStatus::Completed,
                TurnItemBody::AssistantMessage {
                    text: String::new(),
                    streaming: false
                }
            ),
        ]
    );
}
