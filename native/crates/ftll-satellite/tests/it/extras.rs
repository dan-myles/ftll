//! Thread extras on a scripted backend: a fork is exactly its prefix and links back, and a fork
//! from before a cleared session is refused.

use ftll_protocol::{Command, ErrorCode, Reply, TurnItemBody};
use ftll_testkit::{Client, Daemon};

use crate::sidebar::{
    add_project, converse, create_thread, fork, reply_saying, search, transcript, user_ids,
};

#[tokio::test]
async fn a_fork_is_exactly_its_prefix_links_back_and_one_from_before_a_clear_is_refused() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    converse(&mut client, &daemon, &thread.id, "say first answer").await;
    converse(&mut client, &daemon, &thread.id, "say second answer").await;

    let snapshot = transcript(&daemon, &thread.id).await;
    let first_reply = reply_saying(&snapshot, "first answer");
    let forked = fork(&mut client, &thread.id, first_reply.clone()).await;
    assert_eq!(forked.title, "New thread (fork)");
    assert_eq!(forked.project, project.id);
    let users = user_ids(&daemon.backend, &snapshot);
    let at = daemon.backend.forked.lock().unwrap()[0].1.clone();
    assert_eq!(at.keep, users[..1], "the first turn is kept");
    assert_eq!(at.later, users[1..], "and the backend is told where it stops");

    let copied: Vec<TurnItemBody> = transcript(&daemon, &forked.id)
        .await
        .items
        .into_iter()
        .map(|i| i.body)
        .collect();
    assert_eq!(
        copied,
        snapshot.items[..2]
            .iter()
            .map(|i| i.body.clone())
            .collect::<Vec<_>>(),
        "exactly the prefix"
    );
    assert_eq!(
        copied,
        [
            TurnItemBody::UserMessage {
                text: "say first answer".into(),
                attachments: Vec::new(),
            },
            TurnItemBody::AssistantMessage {
                text: "first answer".into(),
                streaming: false
            },
        ]
    );
    let origin = forked.forked_from.expect("the fork links back");
    assert!(!origin.side_chat);
    assert_eq!(origin.thread, thread.id);
    assert_eq!(origin.title, thread.title);
    assert_eq!(origin.item, Some(first_reply));
    converse(
        &mut client,
        &daemon,
        &forked.id,
        "say the fork answers on its own session",
    )
    .await;
    assert_eq!(search(&mut client, "own session").await[0].thread, forked.id);

    let Reply::Thread { thread: side } = client
        .command(Command::ThreadSideChat {
            thread: thread.id.clone(),
        })
        .await
        .unwrap()
    else {
        panic!("side chat")
    };
    let side = transcript(&daemon, &side.id).await;
    let from = side.thread.forked_from.unwrap();
    assert!(from.side_chat && from.thread == thread.id);
    assert_eq!(side.items.len(), snapshot.items.len());

    // After `/clear`, the new session never had the earlier turns, and their ids are gone: a
    // fork from one is refused; one from after the clear is made.
    assert_eq!(
        client
            .command(Command::ThreadClear {
                thread: thread.id.clone(),
            })
            .await,
        Ok(Reply::Accepted)
    );
    converse(&mut client, &daemon, &thread.id, "say after the clear").await;
    let snapshot = transcript(&daemon, &thread.id).await;
    let refused = client
        .command(Command::ThreadFork {
            thread: thread.id.clone(),
            item: Some(reply_saying(&snapshot, "second answer")),
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unsupported);
    assert_eq!(refused.message, ftll_satellite::manage::BEFORE_CLEAR);
    fork(
        &mut client,
        &thread.id,
        reply_saying(&snapshot, "after the clear"),
    )
    .await;
    daemon.stop();
}

#[tokio::test]
async fn imported_history_is_readable_but_cannot_rewind_the_fresh_session() {
    use ftll_protocol::transcript::{Message, Role};
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let import = |messages| Command::ThreadImport {
        repositories: None,
        project: project.id.clone(),
        model: None,
        messages,
    };
    assert_eq!(
        client.command(import(Vec::new())).await.unwrap_err().code,
        ErrorCode::BadRequest
    );
    let Reply::Thread { thread } = client
        .command(import(vec![
            Message {
                role: Role::User,
                text: "Where are the tests?".into(),
            },
            Message {
                role: Role::Assistant,
                text: "In tests/it.".into(),
            },
        ]))
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    let snapshot = transcript(&daemon, &thread.id).await;
    assert_eq!(snapshot.items.len(), 3);
    assert!(
        matches!(&snapshot.items[1].body, TurnItemBody::AssistantMessage { text, .. } if text == "In tests/it.")
    );
    assert!(daemon.backend.prompts.lock().unwrap().is_empty());
    let refused = client
        .command(Command::ThreadRewind {
            thread: thread.id.clone(),
            item: snapshot.items[0].id.clone(),
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unsupported);
    converse(&mut client, &daemon, &thread.id, "say continued").await;
    assert_eq!(transcript(&daemon, &thread.id).await.items.len(), 5);
    daemon.stop();
}

// Move project (N1)
#[tokio::test]
async fn racing_project_moves_keep_one_transcript_and_rebind_the_checkout() {
    use ftll_protocol::{Attachment, Event, Request, RuntimeMode, StreamItem};
    use std::time::Duration;
    let data = tempfile::tempdir().unwrap();
    let source = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut a = Client::connect(daemon.addr).await;
    let mut b = Client::connect(daemon.addr).await;
    let from = add_project(&mut a, source.path()).await;
    let into = add_project(&mut a, target.path()).await;
    let old = create_thread(&mut a, &from).await;
    a.command(Command::ThreadRuntimeModeSet {
        thread: old.id.clone(),
        mode: RuntimeMode::FullAccess,
    })
    .await
    .unwrap();
    a.command(Command::ProjectTrustSet {
        project: into.id.clone(),
        trust: ftll_protocol::ProjectTrust::WithoutProjectConfig,
    })
    .await
    .unwrap();
    let watch = |id| Request::SubscribeThread {
        thread: id,
        after: None,
        log: None,
    };
    a.request(watch(old.id.clone())).await.unwrap();
    let wait = Duration::from_secs(60);
    a.command(Command::MessageSend {
        thread: old.id.clone(),
        text: "say Stored".into(),
        attachments: vec![Attachment::Inline {
            name: "notes.txt".into(),
            mime: "text/plain".into(),
            data: b"history".to_vec().into(),
        }],
        delivery: Default::default(),
    })
    .await
    .unwrap();
    tokio::time::timeout(wait, async {
        loop {
            if let StreamItem::Event(event) = a.next_item_within(wait).await
                && matches!(event.event, Event::RunFinished { .. })
            {
                break;
            }
        }
    })
    .await
    .unwrap();
    let command = Command::ThreadMoveProject {
        model: None,
        thread: old.id.clone(),
        project: into.id.clone(),
        machine: None,
    };
    let left = ftll_protocol::RequestId("move-left".into());
    let right = ftll_protocol::RequestId("move-right".into());
    let (one, two) = tokio::join!(
        a.command_with(left.clone(), command.clone(), Default::default()),
        b.command_with(right.clone(), command.clone(), Default::default())
    );
    let (receipt, moved) = match (one, two) {
        (Ok(Reply::Thread { thread }), Err(_)) => (left, thread),
        (Err(_), Ok(Reply::Thread { thread })) => (right, thread),
        result => panic!("one move should win, got {result:?}"),
    };
    assert_eq!(
        a.command_with(receipt, command, Default::default())
            .await
            .unwrap(),
        Reply::Thread {
            thread: moved.clone()
        }
    );
    assert_ne!(old.id, moved.id);
    assert_eq!(moved.project, into.id);
    assert_eq!(moved.runtime_mode, RuntimeMode::ApprovalRequired);
    assert!(moved.grants.is_empty() && moved.workspace.is_none());
    assert!(!moved.project_config, "the destination's trust wins");
    let history = transcript(&daemon, &moved.id).await;
    assert!(history.session_from.is_some());
    assert_eq!(history.runs.len(), 1);
    assert!(history.items.iter().all(|i| i.thread == moved.id));
    let item = history.items[0].id.clone();
    let read = |thread| Command::AttachmentRead {
        thread,
        item: item.clone(),
        position: 0,
    };
    assert!(a.command(read(old.id.clone())).await.is_err());
    let Reply::Attachment { attachment } = a.command(read(moved.id.clone())).await.unwrap() else {
        panic!("attachment")
    };
    assert_eq!(attachment.data.as_ref(), b"history");
    let mut fresh = Client::connect(daemon.addr).await;
    fresh.request(watch(moved.id.clone())).await.unwrap();
    let status = tokio::time::timeout(wait, async {
        loop {
            if let StreamItem::Git(status) = fresh.next_item_within(wait).await {
                break status;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(
        std::path::Path::new(&status.workspace),
        target.path().canonicalize().unwrap()
    );
    // The old subscriber is still connected. It must have released the old folder.
    tokio::time::timeout(wait, async {
        while daemon.orchestrator.git.watched_folders() != 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    converse(&mut a, &daemon, &moved.id, "say Continued").await;
    assert_eq!(transcript(&daemon, &moved.id).await.runs.len(), 2);
    a.command(Command::MessageSend {
        thread: moved.id.clone(),
        text: "hang".into(),
        attachments: Vec::new(),
        delivery: Default::default(),
    })
    .await
    .unwrap();
    let busy = b
        .command(Command::ThreadMoveProject {
            model: None,
            thread: moved.id.clone(),
            project: from.id,
            machine: None,
        })
        .await
        .unwrap_err();
    assert_eq!(busy.code, ErrorCode::Conflict);
    assert!(busy.message.contains("turn"));
    daemon.stop();
}
