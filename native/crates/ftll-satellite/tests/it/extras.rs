use ftll_protocol::{Command, ErrorCode, Reply};
use ftll_testkit::{Client, Daemon};

use crate::sidebar::{add_project, converse, create_thread, transcript};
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
