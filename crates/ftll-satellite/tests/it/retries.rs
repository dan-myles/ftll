//! Repeated and overlapping requests, failed sends, and connections that end abruptly.

use std::sync::atomic::Ordering;
use std::time::Duration;

use ftll_protocol::composer::Delivery;
use ftll_protocol::{
    Command, ErrorCode, Event, Project, Reply, Request, RunOutcome, StreamItem, Thread, TurnItemBody,
};
use ftll_testkit::{Client, Daemon};

async fn project_in(client: &mut Client, folder: &std::path::Path) -> Project {
    match client
        .command(Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
        })
        .await
    {
        Ok(Reply::Project { project }) => project,
        other => panic!("expected a project, got {other:?}"),
    }
}

async fn thread_in(client: &mut Client, project: &Project) -> Thread {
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

fn send(thread: &Thread, text: &str) -> Command {
    Command::MessageSend {
        thread: thread.id.clone(),
        text: text.into(),
        attachments: Vec::new(),
        delivery: Delivery::Queue,
    }
}

async fn follow(client: &mut Client, thread: &Thread) {
    client
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    assert!(matches!(client.next_item().await, StreamItem::Thread(_)));
}

#[tokio::test]
async fn a_replayed_interrupt_answers_from_its_receipt_and_spares_the_next_run() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = project_in(&mut client, folder.path()).await;
    let thread = thread_in(&mut client, &project).await;

    follow(&mut client, &thread).await;
    let Ok(Reply::MessageSent { run: first, .. }) = client.command(send(&thread, "hang")).await else {
        panic!("message.send returns its run")
    };
    let interrupt = Request::Command(Command::RunInterrupt {
        thread: thread.id.clone(),
        run: first.clone(),
    });
    let id = client.id();
    let answered = client.request_as(id.clone(), interrupt.clone()).await;
    assert_eq!(answered, Ok(Reply::Accepted));

    // Accepted means the backend took the interrupt. Until its event reaches the satellite,
    // another send can succeed as MessageQueued instead of starting the next run.
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if let StreamItem::Event(record) = client.next_item().await
                && let Event::RunFinished { run, outcome, .. } = record.event
                && run == first
            {
                assert!(matches!(outcome, RunOutcome::Interrupted { .. }), "{outcome:?}");
                break;
            }
        }
    })
    .await
    .expect("the first run was interrupted");
    let Ok(Reply::MessageSent { run: second, .. }) = client.command(send(&thread, "hang again")).await else {
        panic!("message.send returns its run")
    };
    // The reply was lost; the client reconnects and resends the same request.
    drop(client);
    let mut client = Client::connect(daemon.addr).await;
    assert_eq!(client.request_as(id, interrupt).await, Ok(Reply::Accepted));
    assert_eq!(
        daemon.backend.interrupts.load(Ordering::SeqCst),
        1,
        "the replay never reached the backend"
    );

    let stale = Command::RunInterrupt {
        thread: thread.id.clone(),
        run: "run_finished_long_ago".into(),
    };
    assert_eq!(client.command(stale).await.unwrap_err().code, ErrorCode::Conflict);
    let queued = client.command(send(&thread, "third")).await;
    assert!(
        matches!(queued, Ok(Reply::MessageQueued { .. })),
        "the second run {second} is still going, so the message waits: {queued:?}"
    );
}

#[tokio::test]
async fn overlapping_retries_of_thread_create_make_one_session_and_share_its_reply() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::Builder::new().prefix("slow").tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut setup = Client::connect(daemon.addr).await;
    let project = project_in(&mut setup, folder.path()).await;

    let create = Request::Command(Command::ThreadCreate {
        project: project.id.clone(),
        title: None,
        model: None,
        workspace: Default::default(),
    });
    let id = setup.id();
    let mut first = Client::connect(daemon.addr).await;
    let mut second = Client::connect(daemon.addr).await;
    let (a, b) = tokio::join!(
        first.request_as(id.clone(), create.clone()),
        second.request_as(id, create)
    );
    assert!(matches!(a, Ok(Reply::Thread { .. })), "got {a:?}");
    assert_eq!(a, b, "the retry waited for the first attempt's reply");
    assert_eq!(daemon.backend.sessions_started.load(Ordering::SeqCst), 1);

    setup
        .request(Request::SubscribeShell { after: None })
        .await
        .unwrap();
    let StreamItem::Shell(shell) = setup.next_item().await else {
        panic!("a shell snapshot")
    };
    assert_eq!(shell.threads.len(), 1);
}

#[tokio::test]
async fn a_failed_send_is_accepted_ends_its_run_failed_and_replays_the_same_reply() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = project_in(&mut client, folder.path()).await;
    let thread = thread_in(&mut client, &project).await;
    follow(&mut client, &thread).await;

    let send = Request::Command(send(&thread, "please fail"));
    let id = client.id();
    let first = client.request_as(id.clone(), send.clone()).await;
    assert!(matches!(first, Ok(Reply::MessageSent { .. })), "got {first:?}");

    let mut error = None;
    let outcome = loop {
        let StreamItem::Event(record) = client.next_item().await else {
            continue;
        };
        match record.event {
            Event::ItemUpserted { item } => {
                if let TurnItemBody::Error { message } = item.body {
                    error = Some(message);
                }
            }
            Event::RunFinished { outcome, .. } => break outcome,
            _ => {}
        }
    };
    assert!(matches!(outcome, RunOutcome::Failed { .. }), "got {outcome:?}");
    assert!(
        error.is_some_and(|m| m.contains("refused")),
        "the failure shows as an error item"
    );

    assert_eq!(
        client.request_as(id, send).await,
        first,
        "a retry gets the same reply"
    );
    assert_eq!(
        daemon.backend.sent.lock().unwrap().len(),
        1,
        "and doesn't send again"
    );
}

#[tokio::test]
async fn a_reset_connection_stops_its_subscriptions() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    let stream = socket.connect(daemon.addr).await.unwrap();
    let mut client = Client::from_stream(stream).await;
    client
        .request(Request::SubscribeShell { after: None })
        .await
        .unwrap();
    assert!(matches!(client.next_item().await, StreamItem::Shell(_)));
    assert_eq!(daemon.orchestrator.live_subscribers(), 1);

    // Linger zero turns the close into a reset, which the daemon reads as an error.
    client.reset();
    for _ in 0..100 {
        if daemon.orchestrator.live_subscribers() == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the subscription outlived its connection");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_finished_attempt_never_releases_a_newer_attempts_request_id() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let add = Command::ProjectAdd {
        path: folder.path().to_str().unwrap().into(),
    };
    let expected = daemon.orchestrator.handle("guard-race".into(), add.clone()).await;
    assert!(expected.is_ok());

    // Many repeats of a request id that already has an outcome, overlapping on several threads:
    // each must get that outcome, never another attempt's failure.
    let mut callers = Vec::new();
    for _ in 0..64 {
        let (orchestrator, add, expected) = (daemon.orchestrator.clone(), add.clone(), expected.clone());
        callers.push(tokio::spawn(async move {
            let mut wrong = 0;
            for _ in 0..200 {
                if orchestrator.handle("guard-race".into(), add.clone()).await != expected {
                    wrong += 1;
                }
            }
            wrong
        }));
    }
    let mut wrong = 0;
    for caller in callers {
        wrong += caller.await.unwrap();
    }
    assert_eq!(wrong, 0, "{wrong} of 12800 repeats got another answer");
}
