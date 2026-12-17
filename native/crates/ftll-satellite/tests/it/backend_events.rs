//! Backend events that repeat or arrive late, as they do when OpenCode's event stream drops and
//! FTLL reads a run back: each item lands once, in its run, and a closed item stays closed.

use std::sync::atomic::Ordering;
use std::time::Duration;

use ftll_backend::{BackendEvent, BackendEventKind, SessionId};
use ftll_protocol::{
    Command, ItemStatus, Reply, RunId, RunOutcome, RunStatus, ThreadId, ThreadSnapshot, TurnItem,
    TurnItemBody,
};
use ftll_testkit::{Client, Daemon};

/// A thread with a run going on the scripted backend, its session and its run.
async fn running(daemon: &Daemon) -> (ThreadId, SessionId, RunId) {
    let folder = tempfile::tempdir().unwrap();
    let mut client = Client::connect(daemon.addr).await;
    let Ok(Reply::Project { project }) = client
        .command(Command::ProjectAdd {
            path: folder.path().to_str().unwrap().into(),
        })
        .await
    else {
        panic!("project.add")
    };
    let Ok(Reply::Thread { thread }) = client
        .command(Command::ThreadCreate {
            project: project.id,
            title: None,
            model: None,
            workspace: Default::default(),
        })
        .await
    else {
        panic!("thread.create")
    };
    let session = SessionId(format!(
        "ses_{}",
        daemon.backend.sessions_started.load(Ordering::SeqCst) - 1
    ));
    let Ok(Reply::MessageSent { run, .. }) = client
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "hang".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
    else {
        panic!("message.send")
    };
    // Keep the folder for the thread's life.
    std::mem::forget(folder);
    (thread.id, session, run)
}

fn event(session: &SessionId, kind: BackendEventKind) -> BackendEvent {
    BackendEvent {
        session: session.clone(),
        run: None,
        kind,
    }
}

fn reply(key: &str, status: ItemStatus, text: &str) -> BackendEventKind {
    BackendEventKind::Item {
        key: key.into(),
        status,
        body: TurnItemBody::AssistantMessage {
            text: text.into(),
            streaming: status == ItemStatus::Running,
        },
        parent: None,
    }
}

fn run_of(snapshot: &ThreadSnapshot, index: usize) -> RunId {
    snapshot.runs[index].id.clone()
}

async fn snapshot(daemon: &Daemon, thread: &ThreadId) -> ThreadSnapshot {
    tokio::time::sleep(Duration::from_millis(50)).await;
    let thread = thread.clone();
    daemon
        .orchestrator
        .read(move |store| store.thread_snapshot(&thread).unwrap().unwrap())
        .await
}

fn replies(snapshot: &ThreadSnapshot, text: &str) -> Vec<TurnItem> {
    snapshot
        .items
        .iter()
        .filter(|i| matches!(&i.body, TurnItemBody::AssistantMessage { text: t, .. } if t.contains(text)))
        .cloned()
        .collect()
}

#[tokio::test]
async fn a_recovered_item_and_its_late_live_copy_are_one_item_in_its_run() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let (thread, session, run) = running(&daemon).await;

    daemon
        .orchestrator
        .on_backend(vec![
            // Read back after the stream came back...
            event(&session, reply("text:msg_a:0", ItemStatus::Completed, "pong")),
            event(
                &session,
                BackendEventKind::RunFinished {
                    outcome: RunOutcome::Completed,
                },
            ),
        ])
        .await;
    daemon.orchestrator.replies_done().await;
    daemon
        .orchestrator
        .on_backend(vec![
            // ...and the live copy, buffered behind it.
            event(&session, reply("text:msg_a:0", ItemStatus::Running, "")),
            event(
                &session,
                BackendEventKind::TextDelta {
                    key: "text:msg_a:0".into(),
                    text: "pong".into(),
                },
            ),
            event(&session, reply("text:msg_a:0", ItemStatus::Completed, "pong")),
        ])
        .await;
    daemon.orchestrator.replies_done().await;

    let snapshot = snapshot(&daemon, &thread).await;
    let pongs = replies(&snapshot, "pong");
    assert_eq!(pongs.len(), 1, "one item: {:?}", snapshot.items);
    assert_eq!(pongs[0].run, Some(run), "in the run it belongs to");
    assert_eq!(
        pongs[0].body,
        TurnItemBody::AssistantMessage {
            text: "pong".into(),
            streaming: false
        },
        "neither reopened nor grown by the late copy"
    );
    assert_eq!(pongs[0].status, ItemStatus::Completed);
}

#[tokio::test]
async fn content_that_settles_after_its_run_ended_joins_that_run() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let (thread, session, run) = running(&daemon).await;
    daemon
        .orchestrator
        .on_backend(vec![
            event(
                &session,
                BackendEventKind::RunFinished {
                    outcome: RunOutcome::Completed,
                },
            ),
            event(
                &session,
                reply("text:msg_late:0", ItemStatus::Completed, "late but done"),
            ),
            event(
                &session,
                reply("text:msg_open:0", ItemStatus::Running, "still going"),
            ),
        ])
        .await;
    daemon.orchestrator.replies_done().await;

    let snapshot = snapshot(&daemon, &thread).await;
    assert_eq!(snapshot.runs[0].status, RunStatus::Completed);
    let late = replies(&snapshot, "late but done");
    assert_eq!(late.len(), 1);
    assert_eq!(late[0].run, Some(run.clone()), "not an orphan with no run");
    let open = replies(&snapshot, "still going");
    assert_eq!(open.len(), 1, "nothing the backend reports is dropped");
    assert_eq!(open[0].run, Some(run), "it stays with the run it came after");
}

#[tokio::test]
async fn a_cancelled_command_does_not_strand_its_retry() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::Builder::new().prefix("slow").tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let Ok(Reply::Project { project }) = client
        .command(Command::ProjectAdd {
            path: folder.path().to_str().unwrap().into(),
        })
        .await
    else {
        panic!("project.add")
    };
    let create = Command::ThreadCreate {
        project: project.id,
        title: None,
        model: None,
        workspace: Default::default(),
    };
    let first = tokio::spawn({
        let (orchestrator, create) = (daemon.orchestrator.clone(), create.clone());
        async move { orchestrator.handle("create-1".into(), create).await }
    });
    while daemon.backend.sessions_started.load(Ordering::SeqCst) == 0 {
        tokio::task::yield_now().await;
    }
    first.abort();
    let _ = first.await;

    let retry = tokio::time::timeout(
        Duration::from_secs(2),
        daemon.orchestrator.handle("create-1".into(), create),
    )
    .await;
    assert!(matches!(retry, Ok(Ok(Reply::Thread { .. }))), "got {retry:?}");
    assert_eq!(
        daemon.backend.sessions_started.load(Ordering::SeqCst),
        1,
        "the first attempt finished on its own and the retry shared it"
    );
}

#[tokio::test]
async fn a_run_the_backend_starts_itself_is_a_run_with_its_approval() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let (thread, session, _) = running(&daemon).await;
    daemon
        .orchestrator
        .on_backend(vec![event(
            &session,
            BackendEventKind::RunFinished {
                outcome: RunOutcome::Completed,
            },
        )])
        .await;
    daemon.orchestrator.replies_done().await;

    // OpenCode wakes on its own (finished background work) and asks for approval.
    let approval = BackendEventKind::Item {
        key: "approval:per_bg".into(),
        status: ItemStatus::Running,
        body: TurnItemBody::ApprovalRequest {
            approval: "per_bg".into(),
            action: "shell".into(),
            resources: vec!["echo hello".into()],
            decision: None,
            kind: ftll_protocol::ApprovalKind::Command,
            always: vec![],
            diff: None,
            reason: None,
            subagent: None,
        },
        parent: None,
    };
    // As the backend reports it: the run named, and the ask in it. One more ask, made on its own,
    // names no run.
    let own = RunId::from("run_own");
    let named = |kind| BackendEvent {
        session: session.clone(),
        run: Some(own.clone()),
        kind,
    };
    let standalone = BackendEventKind::Item {
        key: "approval:per_alone".into(),
        status: ItemStatus::Running,
        body: TurnItemBody::ApprovalRequest {
            approval: "per_alone".into(),
            action: "shell".into(),
            resources: vec!["standalone".into()],
            decision: None,
            kind: ftll_protocol::ApprovalKind::Command,
            always: vec![],
            diff: None,
            reason: None,
            subagent: None,
        },
        parent: None,
    };
    daemon
        .orchestrator
        .on_backend(vec![
            named(BackendEventKind::RunStarted),
            named(approval),
            event(&session, standalone),
        ])
        .await;
    daemon.orchestrator.replies_done().await;

    let snapshot = snapshot(&daemon, &thread).await;
    let alone: Vec<_> = snapshot
        .items
        .iter()
        .filter(|i| matches!(&i.body, TurnItemBody::ApprovalRequest { approval, .. } if approval.as_str() == "per_alone"))
        .collect();
    assert_eq!(alone.len(), 1, "the ask made on its own shows");
    assert_eq!(alone[0].run, None, "in no run: no run's end closes it");
    assert_eq!(snapshot.runs.len(), 2, "a second run: {:?}", snapshot.runs);
    assert_eq!(snapshot.runs[1].status, RunStatus::Running);
    // Approvals: approval-required shows the shell request, so the run waits on the user.
    assert_eq!(snapshot.thread.status, ftll_protocol::ThreadStatus::NeedsApproval);
    let asked: Vec<_> = snapshot
        .items
        .iter()
        .filter(|i| matches!(&i.body, TurnItemBody::ApprovalRequest { approval, .. } if approval.as_str() == "per_bg"))
        .collect();
    assert_eq!(asked.len(), 1, "the approval shows: {:?}", snapshot.items);
    assert_eq!(
        asked[0].run,
        Some(run_of(&snapshot, 1)),
        "in the run OpenCode started"
    );
}

#[tokio::test]
async fn an_end_named_for_an_earlier_run_leaves_the_current_run_open() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let (thread, session, first) = running(&daemon).await;
    let ended = |run: &RunId, outcome: RunOutcome| BackendEvent {
        session: session.clone(),
        run: Some(run.clone()),
        kind: BackendEventKind::RunFinished { outcome },
    };
    daemon
        .orchestrator
        .on_backend(vec![ended(&first, RunOutcome::Completed)])
        .await;
    let mut client = Client::connect(daemon.addr).await;
    let Ok(Reply::MessageSent { run: second, .. }) = client
        .command(Command::MessageSend {
            thread: thread.clone(),
            text: "hang".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
    else {
        panic!("message.send")
    };
    // A late answer to a Stop for the first run, after the second started.
    let stale = RunOutcome::Interrupted {
        reason: "opencode had nothing running".into(),
    };
    daemon.orchestrator.on_backend(vec![ended(&first, stale)]).await;

    let snapshot = snapshot(&daemon, &thread).await;
    let run = snapshot.runs.iter().find(|r| r.id == second).unwrap();
    assert_eq!(run.status, RunStatus::Running, "{run:?}");
    assert!(run.ended_at.is_none());
}

/// The Transcript unit's daemon seed 9585: text streamed into an item and a later update that
/// carries none landed in one batch. The update merges with the item as it stands after that
/// text, so nothing streamed is lost.
#[tokio::test]
async fn text_streamed_in_the_same_batch_survives_a_sparse_update() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let (thread, session, _) = running(&daemon).await;
    daemon
        .orchestrator
        .on_backend(vec![
            event(&session, reply("text:msg_a:0", ItemStatus::Running, "")),
            event(
                &session,
                BackendEventKind::TextDelta {
                    key: "text:msg_a:0".into(),
                    text: "streamed".into(),
                },
            ),
            event(&session, reply("text:msg_a:0", ItemStatus::Completed, "")),
        ])
        .await;

    let snapshot = snapshot(&daemon, &thread).await;
    let streamed = replies(&snapshot, "streamed");
    assert_eq!(streamed.len(), 1, "{:?}", snapshot.items);
    assert_eq!(streamed[0].status, ItemStatus::Completed);

    // The run is still active. A delta arriving in the next batch must
    // not append to the item that opened and closed in the first one.
    daemon
        .orchestrator
        .on_backend(vec![event(
            &session,
            BackendEventKind::TextDelta {
                key: "text:msg_a:0".into(),
                text: "late".into(),
            },
        )])
        .await;
    let id = streamed[0].id.clone();
    let after = daemon
        .orchestrator
        .read(move |store| store.item(&id).unwrap().unwrap())
        .await;
    assert_eq!(after, streamed[0]);
}

#[tokio::test]
async fn the_shell_follows_activity_without_a_transcript_and_reconnects_mid_call() {
    use ftll_protocol::{Event, Request, StreamItem, ThreadStatus};

    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let (thread, session, run) = running(&daemon).await;
    let mut shell = Client::connect(daemon.addr).await;
    shell
        .request(Request::SubscribeShell { after: None })
        .await
        .unwrap();
    let StreamItem::Shell(snapshot) = shell.next_item().await else {
        panic!("expected the shell")
    };
    let updated = snapshot.threads[0].updated_at;
    let next = async |shell: &mut Client, expected: &str| {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
        loop {
            let StreamItem::Event(record) = shell
                .next_item_within(deadline.saturating_duration_since(tokio::time::Instant::now()))
                .await
            else {
                continue;
            };
            assert!(record.event.in_shell());
            if let Event::ThreadStatusChanged {
                activity: Some(line), ..
            } = record.event
            {
                assert!(!line.contains("private"));
                if line == expected {
                    break;
                }
            }
        }
    };
    if snapshot.threads[0].activity.as_deref() != Some("Writing") {
        next(&mut shell, "Writing").await;
    }
    let tool = |key: &str, name: &str| {
        event(
            &session,
            BackendEventKind::Item {
                key: key.into(),
                status: ItemStatus::Running,
                body: TurnItemBody::Tool {
                    name: name.into(),
                    input: serde_json::json!({"file_path": "/private/panel.rs", "query":"private"}),
                    output: None,
                    images: vec![],
                    metadata: serde_json::Value::Null,
                },
                parent: None,
            },
        )
    };
    daemon
        .orchestrator
        .on_backend(vec![tool("a", "grep"), tool("b", "read")])
        .await;
    next(&mut shell, "Reading panel.rs").await;
    let current = crate::sidebar::shell_thread(&daemon, &thread).await.unwrap();
    assert_eq!(current.activity.as_deref(), Some("Reading panel.rs"));
    assert_eq!(current.updated_at, updated);
    daemon
        .orchestrator
        .on_backend(vec![
            tool("c", "fetch"),
            BackendEvent {
                session: session.clone(),
                run: Some(run),
                kind: BackendEventKind::RunFinished {
                    outcome: RunOutcome::Completed,
                },
            },
        ])
        .await;
    let done = crate::sidebar::shell_thread(&daemon, &thread).await.unwrap();
    assert_eq!((done.status, done.activity), (ThreadStatus::Idle, None));
}
