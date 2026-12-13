//! Approvals, questions and runtime modes through the protocol, on a scripted backend.

use std::time::Duration;

use ftll_protocol::RunId;
use ftll_protocol::{
    Answers, ApprovalDecision, Command, ErrorCode, ItemStatus, Project, Reply, Request, RuntimeMode,
    StreamItem, Thread, ThreadSnapshot, ThreadStatus, TurnItem,
};
use ftll_testkit::{Client, Daemon, approval, question};

async fn thread_in(client: &mut Client, folder: &std::path::Path) -> Thread {
    let Ok(Reply::Project { project }) = client
        .command(Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
        })
        .await
    else {
        panic!("the folder is added")
    };
    create_thread(client, &project).await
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

async fn send(client: &mut Client, thread: &Thread, text: &str) -> RunId {
    let sent = client
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: text.into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await;
    let Ok(Reply::MessageSent { run, .. }) = sent else {
        panic!("message.send starts a run, got {sent:?}")
    };
    // Let the backend's request land.
    tokio::time::sleep(Duration::from_millis(100)).await;
    run
}

/// A fresh connection's view of `thread`.
async fn snapshot(daemon: &Daemon, thread: &Thread) -> ThreadSnapshot {
    let mut client = Client::connect(daemon.addr).await;
    client
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    match client.next_item().await {
        StreamItem::Thread(snapshot) => snapshot,
        other => panic!("expected a snapshot, got {other:?}"),
    }
}

fn request_item(snapshot: &ThreadSnapshot) -> TurnItem {
    snapshot
        .items
        .iter()
        .find(|item| item.body.request().is_some())
        .cloned()
        .expect("the thread shows the request")
}

fn approve(thread: &Thread, decision: ApprovalDecision) -> Command {
    Command::ApprovalRespond {
        thread: thread.id.clone(),
        approval: "per_1".into(),
        decision,
    }
}

#[tokio::test]
async fn an_approval_waits_on_the_user_then_records_the_answer_once() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    send(&mut client, &thread, "ask to push").await;

    let waiting = snapshot(&daemon, &thread).await;
    assert_eq!(waiting.thread.status, ThreadStatus::NeedsApproval);
    assert_eq!(request_item(&waiting).status, ItemStatus::Running);

    assert_eq!(
        client.command(approve(&thread, ApprovalDecision::Once)).await,
        Ok(Reply::Accepted)
    );
    let answered = snapshot(&daemon, &thread).await;
    assert_eq!(answered.thread.status, ThreadStatus::Running, "the run goes on");
    let item = request_item(&answered);
    assert_eq!(
        (item.status, item.body),
        (ItemStatus::Completed, approval(Some(ApprovalDecision::Once)))
    );

    assert_eq!(
        client.command(approve(&thread, ApprovalDecision::Once)).await,
        Ok(Reply::Accepted),
        "the same answer again is accepted"
    );
    let other = client.command(approve(&thread, ApprovalDecision::Reject)).await;
    assert_eq!(
        other.unwrap_err().code,
        ErrorCode::Conflict,
        "a different answer is refused"
    );
    assert_eq!(
        *daemon.backend.answered.lock().unwrap(),
        ["per_1 Once"],
        "the agent was answered once"
    );
}

async fn pending_approval(client: &mut Client, thread: &Thread) -> RunId {
    client
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    let Ok(Reply::MessageSent { run, .. }) = client
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "ask to push".into(),
            attachments: vec![],
            delivery: Default::default(),
        })
        .await
    else {
        panic!("a run started")
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        if let StreamItem::Event(record) = client
            .next_item_within(deadline.saturating_duration_since(tokio::time::Instant::now()))
            .await
            && matches!(
                record.event,
                ftll_protocol::Event::ThreadStatusChanged {
                    status: ThreadStatus::NeedsApproval,
                    ..
                }
            )
        {
            break;
        }
    }
    run
}

#[tokio::test]
async fn an_answer_after_the_run_ended_is_expired() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    let run = pending_approval(&mut client, &thread).await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    client
        .command(Command::RunInterrupt {
            thread: thread.id.clone(),
            run,
        })
        .await
        .unwrap();
    loop {
        if let StreamItem::Event(record) = client
            .next_item_within(deadline.saturating_duration_since(tokio::time::Instant::now()))
            .await
            && matches!(record.event, ftll_protocol::Event::RunFinished { .. })
        {
            break;
        }
    }
    let ended = snapshot(&daemon, &thread).await;
    assert_eq!(ended.thread.status, ThreadStatus::Interrupted);
    assert_eq!(ended.runs[0].status, ftll_protocol::RunStatus::Interrupted);
    assert_eq!(
        request_item(&ended).status,
        ItemStatus::Failed,
        "the approval expired with the run"
    );
    let late = client.command(approve(&thread, ApprovalDecision::Once)).await;
    assert_eq!(late.unwrap_err().code, ErrorCode::Expired);
    assert!(
        daemon.backend.answered.lock().unwrap().is_empty(),
        "the backend was never asked"
    );

    // A subsequent backend failure must also survive the final approval refresh.
    let session = ftll_backend::SessionId("ses_0".into());
    daemon
        .orchestrator
        .on_backend(vec![
            ftll_backend::BackendEvent {
                run: None,
                session: session.clone(),
                kind: ftll_backend::BackendEventKind::RunStarted,
            },
            ftll_backend::BackendEvent {
                run: None,
                session,
                kind: ftll_backend::BackendEventKind::RunFinished {
                    outcome: ftll_protocol::RunOutcome::Failed {
                        message: "offline".into(),
                    },
                },
            },
        ])
        .await;
    assert_eq!(
        snapshot(&daemon, &thread).await.thread.status,
        ThreadStatus::Failed
    );
}

#[tokio::test]
async fn an_approval_the_agent_dropped_expires_when_answered() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    send(&mut client, &thread, "ask to push").await;
    daemon
        .backend
        .gone
        .store(true, std::sync::atomic::Ordering::Relaxed);

    let answer = client.command(approve(&thread, ApprovalDecision::Always)).await;
    assert_eq!(answer.unwrap_err().code, ErrorCode::Expired);
    let after = snapshot(&daemon, &thread).await;
    assert_eq!(request_item(&after).status, ItemStatus::Failed);
    assert_eq!(
        after.thread.status,
        ThreadStatus::Running,
        "nothing is waiting on the user any more"
    );
}

#[tokio::test]
async fn a_question_waits_for_input_and_takes_answers_or_a_dismissal() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    send(&mut client, &thread, "question me").await;
    assert_eq!(
        snapshot(&daemon, &thread).await.thread.status,
        ThreadStatus::NeedsInput
    );

    let answers = Answers::from([("q0".to_owned(), vec!["Green".to_owned()])]);
    let respond = |answers: Option<Answers>| Command::QuestionRespond {
        thread: thread.id.clone(),
        request: "frm_1".into(),
        answers,
        files: Default::default(),
    };
    assert_eq!(
        client.command(respond(Some(answers.clone()))).await,
        Ok(Reply::Accepted)
    );
    let item = request_item(&snapshot(&daemon, &thread).await);
    assert_eq!(
        (item.status, item.body),
        (ItemStatus::Completed, question(Some(answers)))
    );
    let dismiss = client.command(respond(None)).await;
    assert_eq!(
        dismiss.unwrap_err().code,
        ErrorCode::Conflict,
        "it was answered already"
    );
}

// Agent questions (U6)
/// A file attached to an answer is kept on the machine and named in the answer; the same answer
/// again is a repeat, another is refused without touching the kept file, and the file goes with
/// its thread.
#[tokio::test]
async fn files_in_an_answer_are_kept_named_and_go_with_the_thread() {
    use ftll_protocol::Attachment;
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let kept = data.path().join("question-files");
    let options = ftll_satellite::manage::Options {
        question_files: Some(kept.clone()),
        ..Default::default()
    };
    let daemon = Daemon::start_with(data.path(), options).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    send(&mut client, &thread, "question me, with files").await;
    let file = |bytes: &[u8]| Attachment::Inline {
        name: "shot.png".into(),
        mime: "image/png".into(),
        data: bytes.to_vec().into(),
    };
    let respond = |bytes: &[u8]| Command::QuestionRespond {
        thread: thread.id.clone(),
        request: "frm_1".into(),
        answers: Some(Answers::from([("q0".to_owned(), vec!["here".to_owned()])])),
        files: [("q0".to_owned(), vec![file(bytes)])].into(),
    };
    assert_eq!(client.command(respond(b"pixels")).await, Ok(Reply::Accepted));
    let answered = daemon.backend.answered.lock().unwrap().clone();
    assert_eq!(answered.len(), 1);
    let item = request_item(&snapshot(&daemon, &thread).await);
    let ftll_protocol::TurnItemBody::UserInputRequest {
        answers: Some(answers),
        ..
    } = &item.body
    else {
        panic!("answered, got {item:?}")
    };
    let path = answers["q0"][1]
        .strip_prefix("Attached file: ")
        .expect("the answer names the file")
        .to_owned();
    assert!(path.starts_with(kept.to_str().unwrap()) && path.ends_with("shot.png"));
    assert_eq!(std::fs::read(&path).unwrap(), b"pixels");
    assert!(answered[0].contains(&path), "the agent got the path");

    assert_eq!(
        client.command(respond(b"pixels")).await,
        Ok(Reply::Accepted),
        "a repeat"
    );
    let other = client.command(respond(b"other")).await;
    assert_eq!(other.unwrap_err().code, ErrorCode::Conflict);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        b"pixels",
        "a kept file never changes"
    );
    assert_eq!(daemon.backend.answered.lock().unwrap().len(), 1);

    let deleted = client
        .command(Command::ThreadDelete {
            thread: thread.id.clone(),
        })
        .await;
    assert_eq!(deleted, Ok(Reply::Accepted));
    assert!(
        !std::path::Path::new(&path).exists(),
        "files go with their thread"
    );
}

#[tokio::test]
async fn approvals_pending_at_a_restart_expire() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    let run = pending_approval(&mut client, &thread).await;
    drop(client);
    daemon.stop();

    let daemon = Daemon::start(data.path()).await;
    let after = snapshot(&daemon, &thread).await;
    assert_eq!(after.runs[0].id, run);
    assert_eq!(after.runs[0].status, ftll_protocol::RunStatus::Interrupted);
    assert_eq!(after.thread.status, ThreadStatus::Interrupted);
    assert_eq!(request_item(&after).status, ItemStatus::Failed);
    let mut client = Client::connect(daemon.addr).await;
    let late = client.command(approve(&thread, ApprovalDecision::Once)).await;
    assert_eq!(late.unwrap_err().code, ErrorCode::Expired);
}

#[tokio::test]
async fn new_threads_start_in_the_default_mode_and_each_thread_can_change_its_own() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let first = thread_in(&mut client, folder.path()).await;
    assert_eq!(first.runtime_mode, RuntimeMode::ApprovalRequired);

    let set_default = Command::DefaultRuntimeModeSet {
        mode: RuntimeMode::FullAccess,
    };
    assert_eq!(client.command(set_default).await, Ok(Reply::Accepted));
    let Ok(Reply::Project { project }) = client
        .command(Command::ProjectAdd {
            path: folder.path().to_str().unwrap().into(),
        })
        .await
    else {
        unreachable!()
    };
    let second = create_thread(&mut client, &project).await;
    assert_eq!(second.runtime_mode, RuntimeMode::FullAccess);

    let set = Command::ThreadRuntimeModeSet {
        thread: first.id.clone(),
        mode: RuntimeMode::AutoAcceptEdits,
    };
    assert_eq!(client.command(set).await, Ok(Reply::Accepted));
    assert_eq!(
        snapshot(&daemon, &first).await.thread.runtime_mode,
        RuntimeMode::AutoAcceptEdits
    );
    client
        .request(Request::SubscribeShell { after: None })
        .await
        .unwrap();
    let StreamItem::Shell(shell) = client.next_item().await else {
        panic!("expected the shell snapshot")
    };
    assert_eq!(shell.default_runtime_mode, RuntimeMode::FullAccess);
}

#[tokio::test]
async fn an_unknown_request_is_not_found() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    let answer = client.command(approve(&thread, ApprovalDecision::Once)).await;
    assert_eq!(answer.unwrap_err().code, ErrorCode::NotFound);
}

#[tokio::test]
async fn an_ask_and_its_reply_in_one_backend_batch_leave_the_thread_running() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    send(&mut client, &thread, "hang").await;
    let item = |status, decision| ftll_backend::BackendEvent {
        run: None,
        session: ftll_backend::SessionId("ses_0".into()),
        kind: ftll_backend::BackendEventKind::Item {
            parent: None,
            key: "approval:per_1".into(),
            status,
            body: approval(decision),
        },
    };
    daemon
        .orchestrator
        .on_backend(vec![
            item(ItemStatus::Running, None),
            item(ItemStatus::Completed, Some(ApprovalDecision::Once)),
        ])
        .await;
    daemon.orchestrator.replies_done().await;
    let after = snapshot(&daemon, &thread).await;
    assert_eq!(request_item(&after).status, ItemStatus::Completed);
    assert_eq!(
        after.thread.status,
        ThreadStatus::Running,
        "nothing waits on the user"
    );
}

fn set_mode(thread: &Thread, mode: RuntimeMode) -> Command {
    Command::ThreadRuntimeModeSet {
        thread: thread.id.clone(),
        mode,
    }
}

fn backend_item(status: ItemStatus, body: ftll_protocol::TurnItemBody) -> ftll_backend::BackendEvent {
    let key = match &body {
        ftll_protocol::TurnItemBody::UserInputRequest { .. } => "question:frm_1",
        _ => "approval:per_1",
    };
    ftll_backend::BackendEvent {
        run: None,
        session: ftll_backend::SessionId("ses_0".into()),
        kind: ftll_backend::BackendEventKind::Item {
            parent: None,
            key: key.into(),
            status,
            body,
        },
    }
}

fn from_subagent(decision: Option<ApprovalDecision>) -> ftll_protocol::TurnItemBody {
    let mut body = approval(decision);
    if let ftll_protocol::TurnItemBody::ApprovalRequest { subagent, .. } = &mut body {
        *subagent = Some("general".into());
    }
    body
}

fn ask(id: &str, resource: &str, subagent: bool) -> ftll_backend::BackendEvent {
    let mut body = approval(None);
    if let ftll_protocol::TurnItemBody::ApprovalRequest {
        approval,
        resources,
        subagent: by,
        ..
    } = &mut body
    {
        *approval = id.into();
        *resources = vec![resource.into()];
        *by = subagent.then(|| "general".into());
    }
    ftll_backend::BackendEvent {
        run: None,
        session: ftll_backend::SessionId("ses_0".into()),
        kind: ftll_backend::BackendEventKind::Item {
            parent: None,
            key: format!("approval:{id}"),
            status: ItemStatus::Running,
            body,
        },
    }
}

fn cards(snapshot: &ThreadSnapshot) -> Vec<(String, ItemStatus)> {
    snapshot
        .items
        .iter()
        .filter_map(|item| Some((item.body.request()?.to_string(), item.status)))
        .collect()
}

// Review 1, item 1; Composer's dispatch hook.
#[tokio::test]
async fn before_its_first_prompt_after_a_start_a_session_is_made_to_ask_ftll() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    send(&mut client, &thread, "hello").await;
    assert_eq!(
        *daemon.backend.calls.lock().unwrap(),
        ["send"],
        "a session the backend just started asks already"
    );
    drop(client);
    daemon.stop();

    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    send(&mut client, &thread, "again").await;
    send(&mut client, &thread, "and again").await;
    assert_eq!(
        *daemon.backend.calls.lock().unwrap(),
        ["prepare ses_0", "send", "send"],
        "after a start, the session is made ready once, before the backend sees a prompt"
    );
}

// Review 3 follow-up: a thread from before FTLL kept its own OpenCode data says to start a new one,
// and never reaches the agent.
#[tokio::test]
async fn a_thread_the_backend_no_longer_knows_says_to_start_a_new_one() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    drop(client);
    daemon.stop();

    let daemon = Daemon::start(data.path()).await;
    daemon
        .backend
        .forgot_sessions
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let mut client = Client::connect(daemon.addr).await;
    let refused = client
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "hello".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
        .expect_err("the message can't go out");
    assert_eq!(refused.message, ftll_satellite::approvals::PRE_ISOLATION);
    assert!(!refused.message.contains('\u{2014}'), "no em dash");
    assert_eq!(
        *daemon.backend.calls.lock().unwrap(),
        ["prepare ses_0"],
        "nothing was sent"
    );
}

// Review 2: FTLL decides each request under the thread's mode.
#[tokio::test]
async fn a_request_the_mode_allows_goes_through_at_once_without_a_card() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    client
        .command(set_mode(&thread, RuntimeMode::FullAccess))
        .await
        .unwrap();
    send(&mut client, &thread, "hang").await;
    daemon
        .orchestrator
        .on_backend(vec![ask("per_a", "rm -rf build", false)])
        .await;
    daemon.orchestrator.replies_done().await;
    assert_eq!(*daemon.backend.answered.lock().unwrap(), ["per_a Once"]);
    let after = snapshot(&daemon, &thread).await;
    assert!(cards(&after).is_empty(), "no card for what the mode allows");
    assert_eq!(after.thread.status, ThreadStatus::Running);
    daemon
        .orchestrator
        .on_backend(vec![ftll_backend::BackendEvent {
            run: None,
            kind: ftll_backend::BackendEventKind::Item {
                parent: None,
                key: "approval:per_a".into(),
                status: ItemStatus::Completed,
                body: approval(Some(ApprovalDecision::Once)),
            },
            ..ask("per_a", "x", false)
        }])
        .await;
    daemon.orchestrator.replies_done().await;
    assert!(
        cards(&snapshot(&daemon, &thread).await)
            .iter()
            .all(|(id, _)| id != "per_a"),
        "the backend's echo of the reply shows nothing either"
    );
}

// Review 2: a mode change applies to the next request; cards already showing stay.
#[tokio::test]
async fn a_mode_change_mid_run_applies_to_the_next_request_and_leaves_cards_for_the_user() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    send(&mut client, &thread, "hang").await;
    daemon
        .orchestrator
        .on_backend(vec![ask("per_a", "ls", false)])
        .await;
    daemon.orchestrator.replies_done().await;
    client
        .command(set_mode(&thread, RuntimeMode::FullAccess))
        .await
        .unwrap();
    daemon
        .orchestrator
        .on_backend(vec![ask("per_b", "ls -la", false)])
        .await;
    daemon.orchestrator.replies_done().await;
    client
        .command(set_mode(&thread, RuntimeMode::ApprovalRequired))
        .await
        .unwrap();
    daemon
        .orchestrator
        .on_backend(vec![ask("per_c", "pwd", false)])
        .await;
    daemon.orchestrator.replies_done().await;

    assert_eq!(*daemon.backend.answered.lock().unwrap(), ["per_b Once"]);
    let after = snapshot(&daemon, &thread).await;
    assert_eq!(
        cards(&after),
        [
            ("per_a".to_owned(), ItemStatus::Running),
            ("per_c".to_owned(), ItemStatus::Running)
        ],
        "asked under approval-required: cards; asked under full access: let through"
    );
    assert_eq!(after.thread.status, ThreadStatus::NeedsApproval);
}

// Review 1, item 3: always allow is a thread rule FTLL keeps and matches.
#[tokio::test]
async fn always_allow_lets_later_and_waiting_requests_it_covers_through_in_that_thread_only() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    send(&mut client, &thread, "hang").await;
    daemon
        .orchestrator
        .on_backend(vec![ask("per_1", "git push", false)])
        .await;
    daemon.orchestrator.replies_done().await;
    daemon
        .orchestrator
        .on_backend(vec![ask("per_waiting", "git push origin", false)])
        .await;
    daemon.orchestrator.replies_done().await;
    assert_eq!(
        client.command(approve(&thread, ApprovalDecision::Always)).await,
        Ok(Reply::Accepted)
    );
    daemon
        .orchestrator
        .on_backend(vec![
            ask("per_later", "git push --tags", false),
            ask("per_other", "rm x", false),
        ])
        .await;
    daemon.orchestrator.replies_done().await;

    let grant = ftll_protocol::PermissionGrant {
        action: "shell".into(),
        pattern: "git push *".into(),
    };
    let after = snapshot(&daemon, &thread).await;
    assert_eq!(
        after.thread.grants,
        std::slice::from_ref(&grant),
        "the thread shows what it allows"
    );
    let mut answered = daemon.backend.answered.lock().unwrap().clone();
    answered.sort();
    assert_eq!(
        answered,
        ["per_1 Always", "per_later Once", "per_waiting Once"],
        "the waiting card and the later request it covers go through, in any order; `rm x` doesn't"
    );
    assert_eq!(
        cards(&after),
        [
            ("per_1".to_owned(), ItemStatus::Completed),
            ("per_waiting".to_owned(), ItemStatus::Completed),
            ("per_other".to_owned(), ItemStatus::Running)
        ]
    );

    let Ok(Reply::Project { project }) = client
        .command(Command::ProjectAdd {
            path: folder.path().to_str().unwrap().into(),
        })
        .await
    else {
        unreachable!()
    };
    let sibling = create_thread(&mut client, &project).await;
    assert!(
        snapshot(&daemon, &sibling).await.thread.grants.is_empty(),
        "grants stay in their thread"
    );
}

// Review 2: nothing waits unseen when the backend won't take an automatic answer.
#[tokio::test]
async fn an_allowed_request_the_backend_wont_take_shows_as_a_card() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    client
        .command(set_mode(&thread, RuntimeMode::FullAccess))
        .await
        .unwrap();
    send(&mut client, &thread, "hang").await;
    daemon
        .backend
        .refuse_answers
        .store(true, std::sync::atomic::Ordering::Relaxed);
    daemon
        .orchestrator
        .on_backend(vec![ask("per_a", "ls", false)])
        .await;
    daemon.orchestrator.replies_done().await;
    let after = snapshot(&daemon, &thread).await;
    assert_eq!(cards(&after), [("per_a".to_owned(), ItemStatus::Running)]);
    assert_eq!(after.thread.status, ThreadStatus::NeedsApproval);
}

fn settled(id: &str, status: ItemStatus) -> ftll_backend::BackendEvent {
    let mut event = ask(id, "ls", false);
    if let ftll_backend::BackendEventKind::Item {
        status: given,
        body: ftll_protocol::TurnItemBody::ApprovalRequest { decision, .. },
        ..
    } = &mut event.kind
    {
        *given = status;
        *decision = (status == ItemStatus::Completed).then_some(ApprovalDecision::Once);
    }
    event
}

// Review 3, item 4: a card shown because an automatic answer failed is the backend's item from
// then on, so what the backend later says of the request updates it.
#[tokio::test]
async fn a_card_shown_after_a_failed_automatic_answer_follows_what_the_backend_says_next() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    client
        .command(set_mode(&thread, RuntimeMode::FullAccess))
        .await
        .unwrap();
    send(&mut client, &thread, "hang").await;
    daemon
        .backend
        .refuse_answers
        .store(true, std::sync::atomic::Ordering::Relaxed);
    daemon
        .orchestrator
        .on_backend(vec![ask("per_a", "ls", false), ask("per_b", "pwd", false)])
        .await;
    daemon.orchestrator.replies_done().await;
    assert_eq!(
        cards(&snapshot(&daemon, &thread).await),
        [
            ("per_a".to_owned(), ItemStatus::Running),
            ("per_b".to_owned(), ItemStatus::Running)
        ]
    );
    daemon
        .orchestrator
        .on_backend(vec![
            settled("per_a", ItemStatus::Completed),
            settled("per_b", ItemStatus::Failed),
        ])
        .await;
    let after = snapshot(&daemon, &thread).await;
    assert_eq!(
        cards(&after),
        [
            ("per_a".to_owned(), ItemStatus::Completed),
            ("per_b".to_owned(), ItemStatus::Failed)
        ],
        "the same cards settle, answered elsewhere and expired; no second card for either"
    );
    assert_eq!(after.thread.status, ThreadStatus::Running);
}

// Review 3, item 4: an automatic answer that fails after the backend settled the request shows
// nothing.
#[tokio::test]
async fn an_automatic_answer_failing_after_the_request_settled_shows_no_card() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    client
        .command(set_mode(&thread, RuntimeMode::FullAccess))
        .await
        .unwrap();
    send(&mut client, &thread, "hang").await;
    daemon
        .backend
        .refuse_answers
        .store(true, std::sync::atomic::Ordering::Relaxed);
    daemon
        .backend
        .delay_ms
        .store(200, std::sync::atomic::Ordering::Relaxed);
    daemon
        .orchestrator
        .on_backend(vec![ask("per_a", "ls", false)])
        .await;
    daemon
        .orchestrator
        .on_backend(vec![settled("per_a", ItemStatus::Failed)])
        .await;
    daemon.orchestrator.replies_done().await;
    let after = snapshot(&daemon, &thread).await;
    assert!(cards(&after).is_empty(), "{:?}", cards(&after));
    assert_eq!(after.thread.status, ThreadStatus::Running);
}

// Review 3, item 9: replies go out from a bounded pool of workers, never holding up the events
// behind them.
#[tokio::test]
async fn automatic_answers_go_out_side_by_side_without_holding_up_backend_events() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    client
        .command(set_mode(&thread, RuntimeMode::FullAccess))
        .await
        .unwrap();
    send(&mut client, &thread, "hang").await;
    daemon
        .backend
        .delay_ms
        .store(200, std::sync::atomic::Ordering::Relaxed);
    let asks: Vec<_> = (0..64)
        .map(|n| ask(&format!("per_{n}"), "ls", n % 2 == 0))
        .collect();
    let started = std::time::Instant::now();
    daemon.orchestrator.on_backend(asks).await;
    let recorded = started.elapsed();
    daemon.orchestrator.replies_done().await;
    let replied = started.elapsed();
    println!("64 requests: recorded in {recorded:?}, all answered in {replied:?}");
    assert!(recorded < std::time::Duration::from_millis(150), "{recorded:?}");
    assert_eq!(daemon.backend.answered.lock().unwrap().len(), 64);
    let most = daemon
        .backend
        .most_answering
        .load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(
        most,
        ftll_satellite::approvals::REPLY_WORKERS,
        "never more at once"
    );
    // One after another would take 12.8s; 16 at a time, 0.8s.
    assert!(replied < std::time::Duration::from_secs(3), "{replied:?}");
    assert!(cards(&snapshot(&daemon, &thread).await).is_empty());
}

// Review 3 follow-up: a revoked grant asks again from the next request.
#[tokio::test]
async fn a_revoked_grant_asks_again_from_the_next_request() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    send(&mut client, &thread, "hang").await;
    daemon
        .orchestrator
        .on_backend(vec![ask("per_1", "git push", false)])
        .await;
    client
        .command(approve(&thread, ApprovalDecision::Always))
        .await
        .unwrap();
    let grant = ftll_protocol::PermissionGrant {
        action: "shell".into(),
        pattern: "git push *".into(),
    };
    let revoke = Command::ThreadGrantRevoke {
        thread: thread.id.clone(),
        grant: grant.clone(),
    };
    assert_eq!(client.command(revoke.clone()).await, Ok(Reply::Accepted));
    assert_eq!(
        client.command(revoke).await,
        Ok(Reply::Accepted),
        "again changes nothing"
    );
    daemon
        .orchestrator
        .on_backend(vec![ask("per_2", "git push --tags", false)])
        .await;
    daemon.orchestrator.replies_done().await;
    let after = snapshot(&daemon, &thread).await;
    assert!(after.thread.grants.is_empty());
    assert_eq!(*daemon.backend.answered.lock().unwrap(), ["per_1 Always"]);
    assert_eq!(
        cards(&after),
        [
            ("per_1".to_owned(), ItemStatus::Completed),
            ("per_2".to_owned(), ItemStatus::Running)
        ]
    );
}

// Review 4, item 8: a request let through stays known until the backend echoes it, however many
// come after; past the bound, an allowed request shows as a card rather than going untracked.
#[tokio::test]
async fn automatic_replies_stay_tracked_until_echoed_and_past_the_bound_requests_show() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    client
        .command(set_mode(&thread, RuntimeMode::FullAccess))
        .await
        .unwrap();
    send(&mut client, &thread, "hang").await;
    let kept = ftll_satellite::approvals::ANSWERED_KEPT;
    let asks: Vec<_> = (0..kept).map(|n| ask(&format!("per_{n}"), "ls", false)).collect();
    daemon.orchestrator.on_backend(asks).await;
    daemon.orchestrator.replies_done().await;
    assert!(cards(&snapshot(&daemon, &thread).await).is_empty());

    daemon
        .orchestrator
        .on_backend(vec![ask("per_over", "ls", false)])
        .await;
    daemon.orchestrator.replies_done().await;
    assert_eq!(
        cards(&snapshot(&daemon, &thread).await),
        [("per_over".to_owned(), ItemStatus::Running)],
        "past the bound it shows"
    );

    // The oldest's echo, after all the others, still shows nothing, and frees a place.
    daemon
        .orchestrator
        .on_backend(vec![settled("per_0", ItemStatus::Completed)])
        .await;
    daemon
        .orchestrator
        .on_backend(vec![ask("per_next", "ls", false)])
        .await;
    daemon.orchestrator.replies_done().await;
    assert_eq!(
        cards(&snapshot(&daemon, &thread).await),
        [("per_over".to_owned(), ItemStatus::Running)]
    );
    assert!(
        daemon
            .backend
            .answered
            .lock()
            .unwrap()
            .iter()
            .any(|a| a == "per_next Once")
    );
}

// Review 2, P2: Stop when only a subagent's request is left.
#[tokio::test]
async fn stop_reaches_the_subagents_when_only_their_requests_are_left() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    let run = send(&mut client, &thread, "hang").await;
    let finished = ftll_backend::BackendEvent {
        run: None,
        session: ftll_backend::SessionId("ses_0".into()),
        kind: ftll_backend::BackendEventKind::RunFinished {
            outcome: ftll_protocol::RunOutcome::Completed,
        },
    };
    daemon
        .orchestrator
        .on_backend(vec![ask("per_child", "rm x", true), finished])
        .await;
    daemon.orchestrator.replies_done().await;
    assert_eq!(
        snapshot(&daemon, &thread).await.thread.status,
        ThreadStatus::NeedsApproval
    );
    let stale = Command::RunInterrupt {
        thread: thread.id.clone(),
        run: "run_older".into(),
    };
    assert_eq!(
        client.command(stale).await.map_err(|e| e.code),
        Err(ftll_protocol::ErrorCode::Conflict),
        "Stop for another run than the last never reaches the subagents"
    );
    let stop = Command::RunInterrupt {
        thread: thread.id.clone(),
        run,
    };
    assert_eq!(
        client.command(stop).await,
        Ok(Reply::Accepted),
        "Stop works with no run of its own"
    );
    assert_eq!(
        daemon
            .backend
            .interrupts
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );
}

// Review 3, item 7: stopping a thread's subagents can't reach a run started meanwhile.
#[tokio::test]
async fn no_run_starts_while_a_thread_stops_its_subagents() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let mut other = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    let run = send(&mut client, &thread, "hang").await;
    let finished = ftll_backend::BackendEvent {
        run: None,
        session: ftll_backend::SessionId("ses_0".into()),
        kind: ftll_backend::BackendEventKind::RunFinished {
            outcome: ftll_protocol::RunOutcome::Completed,
        },
    };
    daemon
        .orchestrator
        .on_backend(vec![ask("per_child", "rm x", true), finished])
        .await;
    daemon
        .backend
        .interrupt_ms
        .store(300, std::sync::atomic::Ordering::Relaxed);
    let stop = Command::RunInterrupt {
        thread: thread.id.clone(),
        run,
    };
    let stopping = tokio::spawn(async move { client.command(stop).await });
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let message = Command::MessageSend {
        thread: thread.id.clone(),
        text: "next".into(),
        attachments: Vec::new(),
        delivery: ftll_protocol::composer::Delivery::Queue,
    };
    assert_eq!(
        other.command(message).await.map_err(|e| e.code),
        Err(ftll_protocol::ErrorCode::Conflict),
        "a message waits until the subagents stopped"
    );
    assert_eq!(stopping.await.unwrap(), Ok(Reply::Accepted));
    send(&mut other, &thread, "next").await;
}

// Review 4, item 5: two Stops for a thread's subagents at once are one Stop; neither releases the
// other's hold on new runs.
#[tokio::test]
async fn two_stops_at_once_for_the_subagents_are_one_and_hold_new_runs_until_done() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let (mut second, mut third) = (
        Client::connect(daemon.addr).await,
        Client::connect(daemon.addr).await,
    );
    let thread = thread_in(&mut client, folder.path()).await;
    let run = send(&mut client, &thread, "hang").await;
    let finished = ftll_backend::BackendEvent {
        run: None,
        session: ftll_backend::SessionId("ses_0".into()),
        kind: ftll_backend::BackendEventKind::RunFinished {
            outcome: ftll_protocol::RunOutcome::Completed,
        },
    };
    daemon
        .orchestrator
        .on_backend(vec![ask("per_child", "rm x", true), finished])
        .await;
    daemon
        .backend
        .interrupt_ms
        .store(300, std::sync::atomic::Ordering::Relaxed);
    let stop = Command::RunInterrupt {
        thread: thread.id.clone(),
        run,
    };
    let first = tokio::spawn({
        let stop = stop.clone();
        async move { client.command(stop).await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let other = tokio::spawn(async move { second.command(stop).await });
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_eq!(first.await.unwrap(), Ok(Reply::Accepted));
    let message = Command::MessageSend {
        thread: thread.id.clone(),
        text: "next".into(),
        attachments: Vec::new(),
        delivery: ftll_protocol::composer::Delivery::Queue,
    };
    let during = third.command(message).await;
    assert_eq!(
        other.await.unwrap(),
        Ok(Reply::Accepted),
        "the second gets the first's outcome"
    );
    assert!(during.is_ok(), "with one Stop, the hold ends with it: {during:?}");
    assert_eq!(
        daemon
            .backend
            .interrupts
            .load(std::sync::atomic::Ordering::SeqCst),
        1,
        "the backend was stopped once"
    );
}

// Review item 7.
#[tokio::test]
async fn a_subagent_request_outlives_the_thread_run_and_expires_at_a_restart() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    send(&mut client, &thread, "hang").await;
    let finished = ftll_backend::BackendEvent {
        run: None,
        session: ftll_backend::SessionId("ses_0".into()),
        kind: ftll_backend::BackendEventKind::RunFinished {
            outcome: ftll_protocol::RunOutcome::Completed,
        },
    };
    daemon
        .orchestrator
        .on_backend(vec![
            backend_item(ItemStatus::Running, from_subagent(None)),
            finished,
        ])
        .await;
    daemon.orchestrator.replies_done().await;
    let after = snapshot(&daemon, &thread).await;
    assert_eq!(
        request_item(&after).status,
        ItemStatus::Running,
        "the subagent still waits"
    );
    assert_eq!(after.thread.status, ThreadStatus::NeedsApproval);
    assert_eq!(
        client.command(approve(&thread, ApprovalDecision::Once)).await,
        Ok(Reply::Accepted)
    );
    assert_eq!(snapshot(&daemon, &thread).await.thread.status, ThreadStatus::Idle);

    let late = ftll_protocol::TurnItemBody::UserInputRequest {
        request: "frm_late".into(),
        title: "Questions".into(),
        questions: Vec::new(),
        answers: None,
        subagent: Some("general".into()),
    };
    daemon
        .orchestrator
        .on_backend(vec![backend_item(ItemStatus::Running, late)])
        .await;
    daemon.orchestrator.replies_done().await;
    assert_eq!(
        snapshot(&daemon, &thread).await.thread.status,
        ThreadStatus::NeedsInput,
        "a request after the run ended still waits on the user"
    );
    drop(client);
    daemon.stop();

    let daemon = Daemon::start(data.path()).await;
    let restarted = snapshot(&daemon, &thread).await;
    assert_eq!(restarted.thread.status, ThreadStatus::Idle);
    assert!(
        restarted
            .items
            .iter()
            .filter(|item| item.body.request().is_some())
            .all(|item| item.status != ItemStatus::Running),
        "nothing asked before the restart still waits"
    );
}

// Review item 8.
#[tokio::test]
async fn two_clients_answering_at_once_are_both_accepted_and_the_agent_hears_once() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut first = Client::connect(daemon.addr).await;
    let mut second = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut first, folder.path()).await;
    send(&mut first, &thread, "ask to push").await;
    daemon
        .backend
        .delay_ms
        .store(100, std::sync::atomic::Ordering::Relaxed);
    let (a, b) = tokio::join!(
        first.command(approve(&thread, ApprovalDecision::Once)),
        second.command(approve(&thread, ApprovalDecision::Once)),
    );
    assert_eq!((a, b), (Ok(Reply::Accepted), Ok(Reply::Accepted)));
    assert_eq!(daemon.backend.answered.lock().unwrap().len(), 1);
    assert_eq!(
        request_item(&snapshot(&daemon, &thread).await).status,
        ItemStatus::Completed
    );
}

// Review item 8.
#[tokio::test]
async fn the_backend_echo_of_an_answer_keeps_what_was_answered() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    send(&mut client, &thread, "question me").await;
    let typed = Answers::from([
        ("q0".to_owned(), vec![" Green ".to_owned()]),
        ("q1".to_owned(), vec![String::new()]),
    ]);
    let respond = |answers: Answers| Command::QuestionRespond {
        thread: thread.id.clone(),
        request: "frm_1".into(),
        answers: Some(answers),
        files: Default::default(),
    };
    assert_eq!(client.command(respond(typed.clone())).await, Ok(Reply::Accepted));
    let echo = Answers::from([("q0".to_owned(), vec!["Green".to_owned()])]);
    daemon
        .orchestrator
        .on_backend(vec![backend_item(
            ItemStatus::Completed,
            question(Some(echo.clone())),
        )])
        .await;
    daemon.orchestrator.replies_done().await;
    assert_eq!(
        client.command(respond(typed)).await,
        Ok(Reply::Accepted),
        "the same answer again is accepted, whatever OpenCode echoed"
    );
    assert_eq!(
        request_item(&snapshot(&daemon, &thread).await).body,
        question(Some(echo))
    );
}

#[tokio::test]
async fn an_oversized_answer_is_refused_before_it_reaches_the_agent() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    send(&mut client, &thread, "question me").await;
    let huge = Answers::from([("q0".to_owned(), vec!["x".repeat(64 * 1024)])]);
    let answer = client
        .command(Command::QuestionRespond {
            thread: thread.id.clone(),
            request: "frm_1".into(),
            answers: Some(huge),
            files: Default::default(),
        })
        .await;
    assert_eq!(answer.unwrap_err().code, ErrorCode::BadRequest);
    assert!(daemon.backend.answered.lock().unwrap().is_empty());
}

// Review items 3 and 8.
#[tokio::test]
async fn opencode_echoing_once_for_always_allow_keeps_the_card_on_always() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    send(&mut client, &thread, "ask to push").await;
    assert_eq!(
        client.command(approve(&thread, ApprovalDecision::Always)).await,
        Ok(Reply::Accepted)
    );
    daemon
        .orchestrator
        .on_backend(vec![backend_item(
            ItemStatus::Completed,
            approval(Some(ApprovalDecision::Once)),
        )])
        .await;
    daemon.orchestrator.replies_done().await;
    assert_eq!(
        request_item(&snapshot(&daemon, &thread).await).body,
        approval(Some(ApprovalDecision::Always)),
        "the echo of the reply FTLL sent doesn't rewrite what the user chose"
    );
}

/// OpenCode config of the project's own: any at all is enough, here an empty `opencode.json`.
fn with_config(folder: &std::path::Path) {
    std::fs::write(folder.join("opencode.json"), "{}").unwrap();
}

fn trust(project: &Project, trust: ftll_protocol::ProjectTrust) -> Command {
    Command::ProjectTrustSet {
        project: project.id.clone(),
        trust,
    }
}

async fn project_at(client: &mut Client, folder: &std::path::Path) -> Project {
    let Ok(Reply::Project { project }) = client
        .command(Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
        })
        .await
    else {
        panic!("project.add")
    };
    project
}

fn create(project: &Project) -> Command {
    Command::ThreadCreate {
        project: project.id.clone(),
        title: None,
        model: None,
        workspace: Default::default(),
    }
}

// Review 5: a project with OpenCode config of its own waits for the user's choice, once per
// project: trust the folder, or run it without its config. Instructions alone need no choice.
#[tokio::test]
async fn a_project_with_its_own_opencode_config_waits_for_the_users_choice() {
    use ftll_protocol::{ErrorCode, ProjectTrust};
    let data = tempfile::tempdir().unwrap();
    let (plain, trusted, without) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    with_config(trusted.path());
    with_config(without.path());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;

    std::fs::write(plain.path().join("AGENTS.md"), "instructions").unwrap();
    let project = project_at(&mut client, plain.path()).await;
    let Ok(Reply::Thread { thread }) = client.command(create(&project)).await else {
        panic!("a project without config needs no choice")
    };
    assert!(thread.project_config);

    let project = project_at(&mut client, trusted.path()).await;
    let refused = client.command(create(&project)).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::Untrusted);
    assert!(
        refused
            .message
            .ends_with("FTLL's modes cover the agent's tool actions, not what this config runs."),
        "{}",
        refused.message
    );
    assert!(!refused.message.contains('\u{2014}'), "no em dash");
    assert_eq!(
        *daemon.backend.project_config.lock().unwrap(),
        [true],
        "no session started"
    );
    client
        .command(trust(&project, ProjectTrust::Trusted))
        .await
        .unwrap();
    let Ok(Reply::Thread { thread }) = client.command(create(&project)).await else {
        panic!("trusted")
    };
    assert!(thread.project_config, "its config runs");

    let project = project_at(&mut client, without.path()).await;
    client
        .command(trust(&project, ProjectTrust::WithoutProjectConfig))
        .await
        .unwrap();
    let Ok(Reply::Thread { thread }) = client.command(create(&project)).await else {
        panic!("run without its config")
    };
    assert!(!thread.project_config, "runs without the project's config");
    assert_eq!(
        *daemon.backend.project_config.lock().unwrap(),
        [true, true, false]
    );

    let projects = match client.command(Command::ProjectList).await {
        Ok(Reply::Projects { projects }) => projects,
        other => panic!("{other:?}"),
    };
    let trusts: Vec<ProjectTrust> = projects.iter().map(|p| p.trust).collect();
    assert!(trusts.contains(&ProjectTrust::Trusted) && trusts.contains(&ProjectTrust::WithoutProjectConfig));
}

// Review 5: config can appear after a thread started; its next prompt waits for the choice.
#[tokio::test]
async fn config_added_to_a_project_later_holds_its_next_prompt_for_the_choice() {
    use ftll_protocol::{ErrorCode, ProjectTrust};
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = project_at(&mut client, folder.path()).await;
    let Ok(Reply::Thread { thread }) = client.command(create(&project)).await else {
        panic!("thread.create")
    };
    with_config(folder.path());
    let message = |text: &str| Command::MessageSend {
        thread: thread.id.clone(),
        text: text.into(),
        attachments: Vec::new(),
        delivery: ftll_protocol::composer::Delivery::Queue,
    };
    let refused = client.command(message("go")).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::Untrusted);
    assert!(
        daemon.backend.sent.lock().unwrap().is_empty(),
        "nothing reached the agent"
    );

    client
        .command(trust(&project, ProjectTrust::WithoutProjectConfig))
        .await
        .unwrap();
    let refused = client.command(message("again")).await.unwrap_err();
    assert_eq!(
        refused.code,
        ErrorCode::Conflict,
        "this thread reads the config; a new one won't"
    );
    assert!(refused.message.ends_with("Start a new thread to keep going."));

    client
        .command(trust(&project, ProjectTrust::Trusted))
        .await
        .unwrap();
    assert!(client.command(message("now")).await.is_ok(), "trusted: it goes");
}

// Approvals, review 6 F4: OpenCode publishes `permission.replied` before it answers the reply's
// HTTP call. An "always allow" whose "once" echo comes first still makes its grant, and the card
// says what the user chose.
#[tokio::test]
async fn an_always_whose_echo_comes_before_its_reply_keeps_its_grant() {
    use std::sync::atomic::Ordering;
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    send(&mut client, &thread, "ask").await;
    daemon.backend.delay_ms.store(250, Ordering::SeqCst);
    let command = approve(&thread, ApprovalDecision::Always);
    let answering = tokio::spawn(async move { client.command(command).await });
    while daemon.backend.answering.load(Ordering::SeqCst) == 0 {
        tokio::task::yield_now().await;
    }
    daemon
        .orchestrator
        .on_backend(vec![backend_item(
            ItemStatus::Completed,
            approval(Some(ApprovalDecision::Once)),
        )])
        .await;
    assert_eq!(answering.await.unwrap(), Ok(Reply::Accepted));
    daemon.orchestrator.replies_done().await;
    let after = snapshot(&daemon, &thread).await;
    assert!(
        !after.thread.grants.is_empty(),
        "the grant holds though the echo came first"
    );
    assert!(
        matches!(
            request_item(&after).body,
            ftll_protocol::TurnItemBody::ApprovalRequest {
                decision: Some(ApprovalDecision::Always),
                ..
            }
        ),
        "the card says what the user chose: {:?}",
        request_item(&after).body
    );
}

// Approvals, review 6 F1: a grant answers only the cards it covers. A mode change made meanwhile
// decides the next requests, not the cards already shown.
#[tokio::test]
async fn a_grant_answers_only_the_cards_it_covers_whatever_the_mode() {
    use std::sync::atomic::Ordering;
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    send(&mut client, &thread, "hang").await;
    daemon
        .orchestrator
        .on_backend(vec![
            ask("per_1", "git push", false),
            ask("per_other", "pwd", false),
        ])
        .await;
    daemon.backend.delay_ms.store(250, Ordering::SeqCst);
    let command = approve(&thread, ApprovalDecision::Always);
    let answering = tokio::spawn(async move { client.command(command).await });
    while daemon.backend.answering.load(Ordering::SeqCst) == 0 {
        tokio::task::yield_now().await;
    }
    let mut other = Client::connect(daemon.addr).await;
    other
        .command(set_mode(&thread, RuntimeMode::FullAccess))
        .await
        .unwrap();
    assert_eq!(answering.await.unwrap(), Ok(Reply::Accepted));
    daemon.orchestrator.replies_done().await;
    let answers = daemon.backend.answered.lock().unwrap().clone();
    assert!(
        !answers.iter().any(|s| s.starts_with("per_other ")),
        "the grant doesn't cover pwd, and its card waits for the user: {answers:?}"
    );
}

// Simulation (seed 10366): the user's answer found the request gone and the daemon expired its
// card. A late update from the backend under the same key leaves it expired.
#[tokio::test]
async fn a_card_the_daemon_expired_stays_expired() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    send(&mut client, &thread, "ask to push").await;
    daemon
        .backend
        .gone
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let answer = client.command(approve(&thread, ApprovalDecision::Once)).await;
    assert_eq!(answer.unwrap_err().code, ErrorCode::Expired);
    daemon
        .orchestrator
        .on_backend(vec![backend_item(ItemStatus::Running, approval(None))])
        .await;
    let after = snapshot(&daemon, &thread).await;
    assert_eq!(
        request_item(&after).status,
        ItemStatus::Failed,
        "it didn't reopen"
    );
}

// Simulation (seed 46425 under the earlier world): an allowed request's reply failed, so it showed
// as a card; the backend sent it again, its reply was tried again, and then it expired. The card
// still ends.
#[tokio::test]
async fn a_card_shown_after_a_failed_reply_still_ends_after_a_retry() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = thread_in(&mut client, folder.path()).await;
    client
        .command(set_mode(&thread, RuntimeMode::FullAccess))
        .await
        .unwrap();
    send(&mut client, &thread, "hang").await;
    daemon
        .backend
        .refuse_answers
        .store(true, std::sync::atomic::Ordering::Relaxed);
    daemon
        .orchestrator
        .on_backend(vec![ask("per_a", "ls", false)])
        .await;
    daemon.orchestrator.replies_done().await;
    // Sent again while the card shows: let through again, and refused again, but only after
    // the request expired meanwhile.
    daemon
        .backend
        .delay_ms
        .store(200, std::sync::atomic::Ordering::SeqCst);
    daemon
        .orchestrator
        .on_backend(vec![ask("per_a", "ls", false)])
        .await;
    daemon
        .orchestrator
        .on_backend(vec![settled("per_a", ItemStatus::Failed)])
        .await;
    daemon.orchestrator.replies_done().await;
    let after = snapshot(&daemon, &thread).await;
    assert_eq!(cards(&after), [("per_a".to_owned(), ItemStatus::Failed)]);
}

#[tokio::test]
async fn managed_policy_caps_defaults_and_stops_existing_threads_until_lowered() {
    use ftll_satellite::approvals::managed;
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let policy = data.path().join("policy.json");
    assert_eq!(managed::read(&policy).await.unwrap(), None);
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let full = Command::DefaultRuntimeModeSet {
        mode: RuntimeMode::FullAccess,
    };
    assert_eq!(client.command(full.clone()).await, Ok(Reply::Accepted));
    let old = thread_in(&mut client, folder.path()).await;
    assert_eq!(old.runtime_mode, RuntimeMode::FullAccess);
    drop(client);
    daemon.stop();

    std::fs::write(
        &policy,
        r#"{"schemaVersion":1,"limits":{"maxRuntimeMode":"auto","oops":1}}"#,
    )
    .unwrap();
    assert!(managed::read(&policy).await.is_err());
    std::fs::write(
        &policy,
        r#"{"schemaVersion":1,"limits":{"maxRuntimeMode":"auto-accept-edits"}}"#,
    )
    .unwrap();
    let options = ftll_satellite::manage::Options {
        max_runtime_mode: managed::read(&policy).await.unwrap(),
        ..Default::default()
    };
    let daemon = Daemon::start_with(data.path(), options).await;
    let mut client = Client::connect(daemon.addr).await;
    let new = thread_in(&mut client, folder.path()).await;
    assert_eq!(new.runtime_mode, RuntimeMode::AutoAcceptEdits);
    let set = |mode| Command::ThreadRuntimeModeSet {
        thread: old.id.clone(),
        mode,
    };
    let prompt = || Command::MessageSend {
        thread: old.id.clone(),
        text: "hello".into(),
        attachments: Vec::new(),
        delivery: ftll_protocol::composer::Delivery::Queue,
    };
    let fork = Command::ThreadFork {
        thread: old.id.clone(),
        item: None,
    };
    let side_chat = Command::ThreadSideChat {
        thread: old.id.clone(),
    };
    for command in [full, set(RuntimeMode::Auto), prompt(), fork, side_chat] {
        let error = client.command(command).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::Forbidden, "{error}");
        assert!(error.message.contains("auto-accept-edits"));
    }
    let before = snapshot(&daemon, &old).await;
    assert!(before.items.is_empty());
    assert_eq!(before.thread.runtime_mode, RuntimeMode::FullAccess);
    assert_eq!(
        client.command(set(RuntimeMode::ApprovalRequired)).await,
        Ok(Reply::Accepted)
    );
    assert!(matches!(
        client.command(prompt()).await,
        Ok(Reply::MessageSent { .. })
    ));
}
